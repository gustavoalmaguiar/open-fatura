-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Credit and debit notes. Each line says which line of which invoice it corrects. The law is
-- Despacho n.º 8632/2014, unless it says otherwise.

alter table document_lines
    add column corrects_document_id uuid,
    -- As it was printed, such as `FT A/1` (Portaria n.º 302/2016, annex I, 4.1.4.19.10).
    add column corrects_document_number text,
    add column corrects_line smallint,
    add column correction_reason text,
    -- Whether the customer gave the units back, or keeps them at another price. A note has to say what
    -- it changes in the invoice (Código do IVA, articles 36(6) and 78(2), and AT, Ofício-Circulado n.º
    -- 25120/2026, point 2). SAF-T has no field for this (docs/duvidas-at.md, 7.2).
    add column units_returned boolean,
    add constraint corrections_are_complete check (
        num_nulls(corrects_document_id, corrects_document_number, corrects_line,
            correction_reason, units_returned) in (0, 5)
    ),
    add constraint corrections_say_why check (
        length(correction_reason) between 1 and 50 and correction_reason ~ '[^[:space:]]'
    ),
    add foreign key (company_id, corrects_document_id, corrects_line) references document_lines;
create index document_lines_corrections on document_lines (company_id, corrects_document_id)
    where corrects_document_id is not null;

-- A draft of a note takes the customer from the invoice, and each line takes the product and the
-- tax. What's in the records may have changed since then. The law doesn't say which customer data a
-- note has in that case (docs/duvidas-at.md, 7.4).
alter table drafts
    add column corrects_document_id uuid,
    add column correction_reason text,
    add foreign key (company_id, corrects_document_id) references documents,
    add constraint customer_comes_from_the_invoice
        check (corrects_document_id is null or customer_id is null);
alter table draft_lines
    add column corrects_line smallint,
    -- Null until someone says it. Nothing guesses.
    add column units_returned boolean,
    add constraint product_comes_from_the_invoice check (
        corrects_line is null
        or num_nonnulls(product_id, vat_category, vat_percent, exemption_code) = 0
    );

-- The credit and debit notes over an invoice that still count.
create function active_notes(p_invoice uuid) returns setof documents language sql stable as $$
    select d.* from documents d
    where d.company_id = current_company()
        and d.id in (
            select l.document_id from document_lines l
            where l.company_id = current_company() and l.corrects_document_id = p_invoice
        )
        and not exists (
            select from cancellations c
            where c.company_id = current_company() and c.document_id = d.id
        )
$$;

-- The last time that something about a document was saved: itself, its notes and their
-- cancellations. After someone confirms a clock that is behind, the series can have earlier times.
create function last_saved_at(p_document uuid) returns bigint language sql stable
    return (
        select epoch(greatest(max(d.saved_at), max(c.saved_at)))
        from documents d
            left join cancellations c
                on c.company_id = current_company() and c.document_id = d.id
        where d.company_id = current_company() and d.id in (
            select p_document
            union
            select l.document_id from document_lines l
            where l.company_id = current_company() and l.corrects_document_id = p_document
        )
    );

create function is_credit_note(p_number text) returns boolean language sql immutable
    return split_part(p_number, ' ', 1) = 'NC';

-- What a line costs without VAT, not rounded.
create function line_net(l document_lines) returns numeric language sql immutable
    return l.quantity * l.unit_price * (100 - l.discount_percent) * 0.01;

-- How many units of a line came back, and how much of it was credited, by notes other than this one.
create function credited_line(
    p_invoice uuid, p_line smallint, p_except uuid, out returned numeric, out net numeric
) language sql stable as $$
    select coalesce(sum(l.quantity) filter (where l.units_returned), 0),
        coalesce(sum(line_net(l)), 0)
    from active_notes(p_invoice) n
        join document_lines l on l.company_id = current_company() and l.document_id = n.id
    where is_credit_note(n.document_number) and n.id is distinct from p_except
        and l.corrects_document_id = p_invoice and l.corrects_line = p_line
$$;

-- What was credited at each VAT rate, by notes other than this one. A note only corrects one
-- invoice, so all of its total counts.
create function credited_taxes(p_invoice uuid, p_except uuid)
    returns table (tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric)
    language sql stable as $$
    select t.tax_region, t.vat_category, t.vat_percent, sum(t.base), sum(t.vat)
    from active_notes(p_invoice) n,
        jsonb_to_recordset(n.taxes) as t(
            tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
        )
    where is_credit_note(n.document_number) and n.id is distinct from p_except
    group by t.tax_region, t.vat_category, t.vat_percent
$$;

-- Refuses a document that corrects something it can't. The application asks before signing, and
-- the tables ask again when it's saved. The invoice has to be locked, or two notes in different
-- series could each take what's left of it.
--
-- The names of the constraints are the ones that `CorrectionError` knows.
create function check_correction(p_document jsonb) returns void language plpgsql as $$
declare
    note documents := jsonb_populate_record(
        -- These two have another format here.
        null::documents, p_document - 'saved_at' - 'content_hash'
    );
    kind text := split_part(note.document_number, ' ', 1);
    lines document_lines[] := array(
        select l from jsonb_populate_recordset(null::document_lines, p_document -> 'lines') l
    );
    corrected uuid[] := array(select distinct l.corrects_document_id from unnest(lines) l);
    invoice documents;
begin
    if kind not in ('NC', 'ND') then
        -- 3.3.9: no returns in sales documents.
        if corrected <> array[null::uuid] then
            raise exception 'a sale doesn''t correct anything' using errcode = 'restrict_violation';
        end if;
        return;
    end if;
    -- 1.4 and 3.3.9: no sales in notes.
    if array_position(corrected, null) is not null then
        raise exception 'every line of a note has to correct something'
            using errcode = 'restrict_violation';
    end if;
    if cardinality(corrected) <> 1 then
        raise exception 'a note corrects one invoice' using errcode = 'restrict_violation';
    end if;
    select * into invoice from documents
        where company_id = current_company() and id = corrected[1];
    -- The signature covers the total, and the limits below only look at the VAT rates.
    if (note.net, note.vat) <> (
        select coalesce(sum(t.base), 0), coalesce(sum(t.vat), 0)
        from jsonb_to_recordset(note.taxes) as t(base numeric, vat numeric)
    ) then
        raise exception 'the VAT rates don''t add up to the total'
            using errcode = 'restrict_violation';
    end if;

    -- Portaria n.º 302/2016, annex I, 4.1.4.19.10.1.
    -- A debit note with a mistake is cancelled (docs/duvidas-at.md, 7.3).
    if split_part(invoice.document_number, ' ', 1) not in ('FT', 'FS', 'FR') then
        raise exception 'only invoices can be corrected'
            using errcode = 'restrict_violation', constraint = 'correction_of_invoice';
    end if;
    -- 3.3.7.
    if exists (
        select from cancellations
        where company_id = current_company() and document_id = invoice.id
    ) then
        raise exception 'the invoice was cancelled'
            using errcode = 'restrict_violation', constraint = 'correction_of_active';
    end if;
    -- Also 3.3.7, even if some units only come back later (docs/duvidas-at.md, 7.7). In a free
    -- invoice, only the units count.
    -- Each note rounds its base, so that one can be all gone before the lines are, or after.
    if kind = 'NC' and invoice.net > 0 and (
        invoice.net = (select sum(t.base) from credited_taxes(invoice.id, note.id) t)
        or not exists (
            select from document_lines o
            where o.company_id = current_company() and o.document_id = invoice.id
                and (credited_line(invoice.id, o.line_number, note.id)).net < line_net(o)
        )
    ) then
        raise exception 'the invoice was already credited in full'
            using errcode = 'restrict_violation', constraint = 'correction_of_something_left';
    end if;
    -- AT, frequently asked question 2769.
    -- The note that takes an invoice out of the scheme doesn't exist yet (docs/duvidas-at.md, 7.5).
    if note.cash_vat <> invoice.cash_vat then
        raise exception 'the invoice has another VAT scheme'
            using errcode = 'restrict_violation', constraint = 'correction_in_scheme';
    end if;
    -- Código do IVA, article 78(1).
    if note.date < invoice.date then
        raise exception 'the note is older than its invoice'
            using errcode = 'restrict_violation', constraint = 'correction_after_invoice';
    end if;

    -- It also covers an invoice or a line that doesn't exist in this company.
    if (note.customer_id, note.customer_code, note.customer_nif, note.customer_name,
            note.customer_address, note.customer_city, note.customer_postal_code,
            note.customer_country)
        is distinct from
        (invoice.customer_id, invoice.customer_code, invoice.customer_nif, invoice.customer_name,
            invoice.customer_address, invoice.customer_city, invoice.customer_postal_code,
            invoice.customer_country)
    then
        raise exception 'the customer isn''t the one in the invoice'
            using errcode = 'restrict_violation';
    end if;
    if exists (
        select from unnest(lines) l
        where not exists (
            select from document_lines o
            where o.company_id = current_company() and o.document_id = invoice.id
                and o.line_number = l.corrects_line
                and invoice.document_number = l.corrects_document_number
                and (o.product_id, o.product_code, o.product_kind, o.product_description, o.unit,
                        o.tax_region, o.vat_category, o.vat_percent)
                    = (l.product_id, l.product_code, l.product_kind, l.product_description, l.unit,
                        l.tax_region, l.vat_category, l.vat_percent)
                and (o.exemption_code, o.exemption_mention)
                    is not distinct from (l.exemption_code, l.exemption_mention)
        )
    ) then
        raise exception 'a line isn''t the one in the invoice'
            using errcode = 'restrict_violation';
    end if;

    -- 3.3.9: a debit note brings nothing back.
    if kind = 'ND' and exists (select from unnest(lines) l where l.units_returned) then
        raise exception 'a debit note doesn''t return units'
            using errcode = 'restrict_violation', constraint = 'correction_returns_units';
    end if;
    -- Otherwise a note could go on after everything was credited (3.3.7).
    if exists (select from unnest(lines) l where l.quantity <= 0) then
        raise exception 'each line of a note needs a quantity'
            using errcode = 'restrict_violation', constraint = 'correction_has_quantity';
    end if;
    -- For the same reason. It would take neither units nor value from the invoice, or so little that
    -- the rounding hides it.
    if exists (select from unnest(lines) l where not l.units_returned and line_net(l) = 0)
        or (
            note.net = 0 and note.vat = 0
            and not exists (select from unnest(lines) l where l.units_returned)
        )
    then
        raise exception 'a line doesn''t change anything in the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_changes_something';
    end if;
    -- 3.2.7. No more units come back than the ones that were sold. If they came back for less, the
    -- rest can be credited later. A debit note only charges the ones that stay with the customer:
    -- others would be a new sale (3.3.9), even if they were left out by mistake (docs/duvidas-at.md,
    -- 7.6). It can still undo a discount, even one of everything: 3.3.7 only forbids credit notes
    -- there.
    if exists (
        select from (
            select l.corrects_line as line,
                coalesce(sum(l.quantity) filter (where l.units_returned), 0) as returned,
                coalesce(max(l.quantity) filter (where not l.units_returned), 0) as kept
            from unnest(lines) l group by l.corrects_line
        ) n
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = n.line
            cross join lateral (
                select (credited_line(invoice.id, n.line, note.id)).returned + n.returned as returned
            ) t
        where case when kind = 'NC' then greatest(t.returned, n.kept) else t.returned + n.kept end
            > o.quantity
    ) then
        raise exception 'the quantity is more than what''s left of the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_quantity';
    end if;
    -- What a debit note adds has no limit, and can't be credited (docs/duvidas-at.md, 7.3).
    if kind = 'ND' then
        return;
    end if;
    if exists (
        select from unnest(lines) l
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = l.corrects_line
        where l.unit_price * (100 - l.discount_percent) > o.unit_price * (100 - o.discount_percent)
    ) then
        raise exception 'the price is higher than in the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_price';
    end if;
    -- After a discount, the units that come back are worth less.
    if exists (
        select from (
            select l.corrects_line as line, sum(line_net(l)) as net
            from unnest(lines) l group by l.corrects_line
        ) n
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = n.line
        where (credited_line(invoice.id, n.line, note.id)).net + n.net > line_net(o)
    ) then
        raise exception 'the value is more than what''s left of the line'
            using errcode = 'restrict_violation', constraint = 'correction_within_value';
    end if;
    -- With the quantities and the values above, only the rounding of each note can get here
    -- (docs/duvidas-at.md, 7.1).
    if exists (
        select from (
            select t.tax_region, t.vat_category, t.vat_percent, sum(t.base) as base,
                sum(t.vat) as vat
            from (
                select * from credited_taxes(invoice.id, note.id)
                union all
                select * from jsonb_to_recordset(note.taxes) as t(
                    tax_region text, vat_category text, vat_percent numeric, base numeric,
                    vat numeric
                )
            ) t
            group by t.tax_region, t.vat_category, t.vat_percent
        ) c
        where not exists (
            select from jsonb_to_recordset(invoice.taxes) as i(
                tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
            )
            where (i.tax_region, i.vat_category, i.vat_percent)
                    = (c.tax_region, c.vat_category, c.vat_percent)
                and i.base >= c.base and i.vat >= c.vat
        )
    ) then
        raise exception 'the total is more than what''s left of the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_total';
    end if;
end $$;

-- Whoever corrects or cancels an invoice waits here for the others.
create function hold_document(p_document uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform from documents where company_id = current_company() and id = p_document
        for no key update;
end $$;
revoke execute on function hold_document from public;
grant execute on function hold_document to open_fatura_app;

create function check_corrections() returns trigger language plpgsql as $$
declare
    document documents;
begin
    for document in
        select d.* from documents d
        where d.company_id = current_company()
            and d.id in (select a.document_id from added a)
            and (
                split_part(d.document_number, ' ', 1) in ('NC', 'ND')
                or exists (
                    select from added a
                    where a.document_id = d.id and a.corrects_document_id is not null
                )
            )
    loop
        perform hold_document(a.corrects_document_id)
            from (
                select distinct corrects_document_id from added
                where document_id = document.id order by corrects_document_id
            ) a;
        perform check_correction(document_json(document));
    end loop;
    return null;
end $$;
create trigger corrects_what_it_can after insert on document_lines
    referencing new table as added
    for each statement execute function check_corrections();

-- The same as before, and also not while there are notes (3.3.8).
create or replace function check_cancellation() returns trigger language plpgsql as $$
begin
    -- Decreto-Lei n.º 28/2019, article 11(2)(c).
    if exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    ) then
        raise exception 'the company is stopped' using errcode = 'restrict_violation';
    end if;
    perform hold_document(new.document_id);
    if exists (select from active_notes(new.document_id)) then
        raise exception 'the document has notes that still count'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;

-- The same as before for sales. In a note, almost everything comes from the invoice, together with
-- the notes that it already has, so that nobody issues another one without having seen them.
create or replace function draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'series_id', d.series_id,
            'date', d.date,
            'cash_vat', (
                select s.cash_vat from series s
                where s.company_id = current_company() and s.id = d.series_id
            ),
            'customer', case
                when d.corrects_document_id is null then (
                    select to_jsonb(c) from customers c
                    where c.company_id = current_company() and c.id = d.customer_id
                )
                when i.customer_id is not null then jsonb_build_object(
                    'id', i.customer_id,
                    'code', i.customer_code,
                    'nif', i.customer_nif,
                    'name', i.customer_name,
                    'address', i.customer_address,
                    'city', i.customer_city,
                    'postal_code', i.customer_postal_code,
                    'country', i.customer_country
                )
            end,
            'corrects', case when d.corrects_document_id is not null then jsonb_build_object(
                'id', i.id,
                'document_number', i.document_number,
                'date', i.date,
                'last_saved_at', last_saved_at(i.id),
                'reason', d.correction_reason,
                'cancelled', exists (
                    select from cancellations c
                    where c.company_id = current_company() and c.document_id = i.id
                ),
                'taxes', i.taxes,
                'credited', (
                    select coalesce(jsonb_agg(
                        to_jsonb(t) || jsonb_build_object(
                            'vat_percent', t.vat_percent::text,
                            'base', t.base::text,
                            'vat', t.vat::text
                        )
                        order by t.tax_region, t.vat_category, t.vat_percent
                    ), '[]')
                    from credited_taxes(i.id, null) t
                ),
                'notes', (
                    select coalesce(jsonb_agg(n.document_number order by n.document_number), '[]')
                    from active_notes(i.id) n
                )
            ) end,
            'lines', (
                select coalesce(jsonb_agg(
                    to_jsonb(l) || jsonb_build_object(
                        'quantity', l.quantity::text,
                        'unit_price', l.unit_price::text,
                        'discount_percent', l.discount_percent::text,
                        'vat_percent', l.vat_percent::text,
                        'product', (
                            select to_jsonb(p) from products p
                            where p.company_id = current_company() and p.id = l.product_id
                        )
                    ) || case when o.line_number is null then '{}' else jsonb_build_object(
                        'product', jsonb_build_object(
                            'id', o.product_id,
                            'code', o.product_code,
                            'kind', o.product_kind,
                            'description', o.product_description,
                            'unit', o.unit
                        ),
                        'description', coalesce(l.description, o.description),
                        'tax_region', o.tax_region,
                        'vat_category', o.vat_category,
                        'vat_percent', o.vat_percent::text,
                        'exemption_code', o.exemption_code,
                        'corrects', jsonb_build_object(
                            'line_number', o.line_number,
                            'quantity', o.quantity::text,
                            'unit_price', o.unit_price::text,
                            'discount_percent', o.discount_percent::text,
                            'exemption_mention', o.exemption_mention,
                            'returned_quantity',
                                (credited_line(i.id, o.line_number, null)).returned::text,
                            'credited_net',
                                (credited_line(i.id, o.line_number, null)).net::text
                        )
                    ) end
                    order by l.line_number
                ), '[]')
                from draft_lines l
                    left join document_lines o on o.company_id = current_company()
                        and o.document_id = i.id and o.line_number = l.corrects_line
                where l.company_id = current_company() and l.draft_id = d.id
            )
        )
        from drafts d
            left join documents i
                on i.company_id = current_company() and i.id = d.corrects_document_id
        where d.company_id = current_company() and d.id = p_draft
    );

-- Nobody else can change the draft or its lines until the end of the transaction. If it's a note, it
-- also locks the invoice and says which one it is. The order is always the same: the draft, the
-- invoice and the series. It doesn't read the draft any more, because the invoice is checked first.
drop function lock_draft;
create function lock_draft(p_draft uuid) returns uuid language plpgsql as $$
declare
    invoice uuid;
begin
    select corrects_document_id into invoice
        from drafts where company_id = current_company() and id = p_draft for update;
    perform from draft_lines
        where company_id = current_company() and draft_id = p_draft
        order by line_number for update;
    if invoice is not null then
        perform hold_document(invoice);
    end if;
    return invoice;
end $$;

-- The same as before, but a note isn't compared with the customer's record. `check_correction`
-- compares it with the invoice.
create or replace function issue_document(p_document jsonb) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    document documents := jsonb_populate_record(
        null::documents,
        p_document || jsonb_build_object(
            'company_id', company,
            'saved_at', to_timestamp((p_document ->> 'saved_at')::bigint),
            'content_hash', '\x' || (p_document ->> 'content_hash')
        )
    );
begin
    -- The time belongs to this transaction, like the number and the signature.
    if document.saved_at not between date_trunc('second', transaction_timestamp())
        and clock_timestamp()
    then
        raise exception 'the time isn''t the one of this transaction'
            using errcode = 'restrict_violation';
    end if;

    if not exists (
        select from series
        where company_id = current_company() and id = document.series_id
            and cash_vat = document.cash_vat
    ) then
        raise exception 'the series has another VAT scheme' using errcode = 'restrict_violation';
    end if;
    -- The triggers check the number and move the series. They also lock the identity of the
    -- customer and the products, so from here on nobody can change it.
    insert into documents select document.*;
    insert into document_lines
        select line.*
        from jsonb_array_elements(p_document -> 'lines') as item,
            jsonb_populate_record(
                null::document_lines,
                item || jsonb_build_object('company_id', company, 'document_id', document.id)
            ) as line;
    if not found then
        raise exception 'a document needs lines' using errcode = 'restrict_violation';
    end if;

    -- The copies were made before that, so something can have changed in between.
    if document.customer_id is not null
        and split_part(document.document_number, ' ', 1) not in ('NC', 'ND')
        and not exists (
            select from customers
            where company_id = current_company() and id = document.customer_id
                and code = document.customer_code
                and coalesce(nif, '999999990') = document.customer_nif
                and name = document.customer_name
        )
    then
        raise exception 'the customer changed' using errcode = 'serialization_failure';
    end if;
    if exists (
        select from document_lines l
        where l.company_id = current_company() and l.document_id = document.id and not exists (
            select from products p
            where p.company_id = current_company() and p.id = l.product_id
                and p.code = l.product_code and p.description = l.product_description
        )
    ) then
        raise exception 'a product changed' using errcode = 'serialization_failure';
    end if;

    delete from drafts where company_id = current_company() and id = document.id;
    if not found then
        raise exception 'the document needs a draft' using errcode = 'restrict_violation';
    end if;
end $$;
