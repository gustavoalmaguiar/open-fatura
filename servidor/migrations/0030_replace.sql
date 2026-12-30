-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An invoice in the place of another that was wrong, when the customer kept the original and it can't be
-- cancelled. First a credit note takes all that is left of it, and then the new invoice says which one it
-- corrects and when the sale was (AT, Ofício-Circulado n.º 25131/2026, points 65 and 66).
--
-- The AT only accepts this until Directive (EU) 2025/516 is in place, and says no date. That only the customer
-- changes, and everything about receipts and debit notes, is our choice (docs/base-de-dados.md).

alter table documents
    add column replaces_document_id uuid,
    -- As it was printed, such as `FT A/1`.
    add column replaces_document_number text,
    add column replaces_document_date date,
    -- The credit note that took what was left.
    add column replaces_note_id uuid,
    -- The credit notes before that one that only undid the wrong invoice, as someone said. The others were real, and the
    -- sale is worth less.
    add column replaces_undone_notes uuid[],
    add constraint replacements_are_complete check (
        num_nulls(replaces_document_id, replaces_document_number, replaces_document_date, replaces_note_id)
            in (0, 4)
    ),
    add constraint only_replacements_undo_notes check (
        replaces_undone_notes is null or replaces_document_id is not null and cardinality(replaces_undone_notes) > 0
    ),
    add foreign key (company_id, replaces_document_id) references documents,
    add foreign key (company_id, replaces_note_id) references documents;
create index documents_replacements on documents (company_id, replaces_document_id)
    where replaces_document_id is not null;

-- The invoice that is in the place of another, if it still counts. There is never more than one.
create function active_replacement(p_invoice uuid) returns setof documents language sql stable as $$
    select d.* from documents d
    where d.company_id = current_company() and d.replaces_document_id = p_invoice
        and not exists (
            select from cancellations c
            where c.company_id = current_company() and c.document_id = d.id
        )
$$;

-- As `credited_line`, for all the lines at once, and by notes other than these.
create function credited_lines(p_invoice uuid, p_without uuid[])
    returns table (line smallint, returned numeric, net numeric) language sql stable as $$
    select l.corrects_line, coalesce(sum(l.quantity) filter (where l.units_returned), 0),
        coalesce(sum(line_net(l)), 0)
    from active_notes(p_invoice) n
        join document_lines l on l.company_id = current_company() and l.document_id = n.id
    where is_credit_note(n.document_number) and n.id <> all(p_without)
        and l.corrects_document_id = p_invoice
    group by l.corrects_line
$$;

-- What the lines of an invoice still have at each rate, after the notes other than these, to the cent. Each line has the
-- rate that it has now. It doesn't depend on what each note rounded.
create function left_in_lines(p_invoice uuid, p_without uuid[])
    returns table (tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric)
    language sql stable as $$
    select o.tax_region, t.vat_category, t.vat_percent,
        round(sum(greatest(line_net(o) - coalesce(c.net, 0), 0)), 2),
        round(sum(greatest(line_net(o) - coalesce(c.net, 0), 0)) * t.vat_percent * 0.01, 2)
    from document_lines o
        left join credited_lines(p_invoice, p_without) c on c.line = o.line_number
        cross join lateral current_tax(p_invoice, o.line_number, null) t
    where o.company_id = current_company() and o.document_id = p_invoice
    group by o.tax_region, t.vat_category, t.vat_percent
$$;

create function check_replacement(new_invoice documents) returns void language plpgsql as $$
declare
    wrong documents;
    note documents;
    -- The sale is what it was before these.
    without uuid[] := coalesce(new_invoice.replaces_undone_notes, '{}') || new_invoice.replaces_note_id;
begin
    select * into wrong from documents
        where company_id = current_company() and id = new_invoice.replaces_document_id;
    select * into note from active_notes(wrong.id) where id = new_invoice.replaces_note_id;
    if split_part(new_invoice.document_number, ' ', 1) <> 'FT'
        or split_part(wrong.document_number, ' ', 1) not in ('FT', 'FS', 'FR')
        or (wrong.document_number, wrong.date)
            <> (new_invoice.replaces_document_number, new_invoice.replaces_document_date)
        or wrong.cash_vat <> new_invoice.cash_vat
    then
        raise exception 'only an invoice takes the place of another' using errcode = 'restrict_violation';
    end if;
    if exists (
        select from cancellations where company_id = current_company() and document_id = wrong.id
    ) then
        raise exception 'the invoice was cancelled' using errcode = 'restrict_violation';
    end if;
    if exists (select from active_replacement(wrong.id) r where r.id <> new_invoice.id) then
        raise exception 'the invoice already has another in its place' using errcode = 'restrict_violation';
    end if;
    -- Also of its notes: one that corrects the VAT can have been paid by itself.
    if exists (select from active_receipt_lines(wrong.id)) or exists (
        select from active_notes(wrong.id) n cross join lateral active_receipt_lines(n.id)
    ) then
        raise exception 'the invoice has receipts' using errcode = 'restrict_violation';
    end if;
    -- One that corrects only the VAT is already in what the credit note took.
    if exists (select from active_notes(wrong.id) n where only_adds_value(n.id, n.document_number)) then
        raise exception 'the invoice has debit notes' using errcode = 'restrict_violation';
    end if;
    -- The credit note comes first, and leaves nothing.
    if note.id is null or not is_credit_note(note.document_number) or note.date > new_invoice.date
        or not is_credited_in_full(wrong.id, null)
    then
        raise exception 'the invoice wasn''t credited in full' using errcode = 'restrict_violation';
    end if;
    -- One that corrects only the VAT undoes nothing, and says which rate the sale has.
    if cardinality(without) <> (
        select count(*) from active_notes(wrong.id) n
        where n.id = any(without) and is_credit_note(n.document_number) and exists (
            select from document_lines l
            where l.company_id = current_company() and l.document_id = n.id and l.charged_vat_percent is null
        )
    ) then
        raise exception 'only the credit notes of the wrong invoice undo it' using errcode = 'restrict_violation';
    end if;
    if (new_invoice.customer_nif, new_invoice.customer_name, new_invoice.customer_address,
            new_invoice.customer_city, new_invoice.customer_postal_code, new_invoice.customer_country)
        = (wrong.customer_nif, wrong.customer_name, wrong.customer_address, wrong.customer_city,
            wrong.customer_postal_code, wrong.customer_country)
    then
        raise exception 'the customer is the same' using errcode = 'restrict_violation';
    end if;
    -- The lines are the ones of the wrong invoice, with the units that didn't come back, the VAT that they have now and the
    -- day of the sale, before the notes that only undid it. Someone who only changes the customer can't change anything else without noticing.
    if exists (
        select from (
            select * from document_lines
            where company_id = current_company() and document_id = new_invoice.id
        ) l
            full join (
                select row_number() over (order by o.line_number) as place, (o).*,
                    o.quantity - coalesce(c.returned, 0) as units_left,
                    line_net(o) - coalesce(c.net, 0) as value_left, t.vat_category as category, t.vat_percent as percent,
                    t.exemption_code as reason, t.exemption_mention as mention
                from document_lines o
                    left join credited_lines(wrong.id, without) c on c.line = o.line_number
                    cross join lateral current_tax(wrong.id, o.line_number, null) t
                where o.company_id = current_company() and o.document_id = wrong.id
                    and coalesce(c.returned, 0) < o.quantity
            ) o on o.place = l.line_number
        where (l.product_id, l.product_code, l.product_kind, l.product_description, l.description, l.unit, l.quantity,
                l.tax_region, l.vat_category, l.vat_percent, l.exemption_code, l.exemption_mention, l.tax_point_date)
            is distinct from
            (o.product_id, o.product_code, o.product_kind, o.product_description, o.description, o.unit, o.units_left,
                o.tax_region, o.category, o.percent, o.reason, o.mention, o.tax_point_date)
            -- The price that the notes left may not end. Unless one of them changed it, it's written as it was.
            or abs(line_net(l) - o.value_left) > 0.005 + o.units_left * 0.000000001
            -- What is left of units that came back for less than they cost isn't of the others.
            or line_net(l) > 0.005 + o.units_left * o.unit_price * (100 - o.discount_percent) * 0.01
            or (l.unit_price, l.discount_percent) <> (o.unit_price, o.discount_percent)
                and o.value_left = o.units_left * o.unit_price * (100 - o.discount_percent) * 0.01
    ) then
        raise exception 'the lines aren''t the ones of the wrong invoice' using errcode = 'restrict_violation';
    end if;
    -- Not with the amounts of the note: it also has what the ones before it rounded (0025_settle_notes.sql), and someone
    -- accepted that. More than this isn't rounding.
    if exists (
        select from jsonb_to_recordset(new_invoice.taxes) as l(
            tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
        )
            full join left_in_lines(wrong.id, without) r using (tax_region, vat_category, vat_percent)
        where abs(round(coalesce(l.base, 0), 2) - coalesce(r.base, 0)) > 0.02
            or abs(round(coalesce(l.vat, 0), 2) - coalesce(r.vat, 0)) > 0.02
    ) then
        raise exception 'the amounts aren''t what was left of the invoice' using errcode = 'restrict_violation';
    end if;
end $$;

create index audit_log_replacements on audit_log (company_id, document_id)
    where action = 'replaced an invoice';

-- After the lines, which come after the document.
create function check_replacements() returns trigger language plpgsql as $$
declare
    document documents;
begin
    for document in
        select d.* from documents d
        where d.company_id = current_company() and d.replaces_document_id is not null
            and d.id in (select a.document_id from added a)
    loop
        -- The invoice always comes first, as when a note is cancelled.
        perform hold_document(document.replaces_document_id);
        perform hold_document(document.replaces_note_id);
        perform check_replacement(document);
        -- As a cancellation, each one is also in the log. Whoever counts with the wrong invoice looks there too.
        insert into audit_log (company_id, user_code, action, details) values (
            document.company_id, document.user_code, 'replaced an invoice',
            jsonb_build_object('document_id', document.replaces_document_id, 'replacement', document.id)
        );
    end loop;
    -- What is wrong now is corrected in the invoice that counts.
    if exists (
        select from added a cross join lateral active_replacement(a.corrects_document_id)
        where a.corrects_document_id is not null
    ) then
        raise exception 'the invoice has another in its place'
            using errcode = 'restrict_violation', constraint = 'correction_of_current';
    end if;
    return null;
end $$;
create trigger replaces_what_it_can after insert on document_lines
    referencing new table as added
    for each statement execute function check_replacements();

-- Everything above is about the lines, so one without them would get past it. The lines come after the document,
-- and only at the end is it certain that there are none.
create function check_replacement_lines() returns trigger language plpgsql as $$
begin
    if not exists (
        select from document_lines
        where company_id = new.company_id and document_id = new.id
    ) then
        raise exception 'the new invoice has no lines' using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create constraint trigger replaces_with_lines after insert on documents
    deferrable initially deferred
    for each row when (new.replaces_document_id is not null)
    execute function check_replacement_lines();

-- The new invoice counts with every note of the wrong one: the credit notes took what it charged, and the ones that
-- correct the VAT say which rate it has. Without any of them, the sale would be in two invoices, or in none.
create function keep_replaced_note() returns trigger language plpgsql as $$
declare
    wrong uuid := (
        select l.corrects_document_id from document_lines l
        where l.company_id = current_company() and l.document_id = new.document_id
            and l.corrects_document_id is not null
        limit 1
    );
begin
    -- As in `check_replacements`.
    perform hold_document(wrong) where wrong is not null;
    perform hold_document(new.document_id);
    if exists (select from active_replacement(wrong)) then
        raise exception 'an invoice came after this note' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
-- They run in the order of their names. `not_in_a_copy` comes first (0026_restored_copies.sql), or a copy that was put
-- back would give another reason.
create trigger replaced_note_stays before insert on cancellations
    for each row execute function keep_replaced_note();

-- What someone accepted before issuing the new invoice. The application can't write anything else in the log.
create function log_replacement(p_invoice uuid, p_confirmed text[]) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    -- Before looking at anything.
    perform session_code();
    insert into audit_log (company_id, user_code, action, details)
        select d.company_id, d.user_code, 'confirmed an invoice in the place of another',
            jsonb_build_object('document_id', d.id, 'confirmed', p_confirmed)
        from documents d
        where d.company_id = current_company() and d.id = p_invoice
            and d.replaces_document_id is not null and d.user_code = session_code();
    if not found then
        raise exception 'there is no such invoice' using errcode = 'restrict_violation';
    end if;
end $$;
revoke execute on function log_replacement from public;
grant execute on function log_replacement to open_fatura_app;

-- The invoices that this one took the place of, and the notes that only undid each one.
create function replaced_by_this(p_invoice uuid)
    returns table (invoice uuid, undone uuid[], saved_at timestamptz) language sql stable as $$
    with recursive before as (
        select d.replaces_document_id as invoice, d.replaces_undone_notes || d.replaces_note_id as undone
        from documents d
        where d.company_id = current_company() and d.id = p_invoice and d.replaces_document_id is not null
        union all
        select d.replaces_document_id, d.replaces_undone_notes || d.replaces_note_id
        from before b join documents d on d.company_id = current_company() and d.id = b.invoice
        where d.replaces_document_id is not null
    )
    select b.invoice, b.undone, d.saved_at
    from before b join documents d on d.company_id = current_company() and d.id = b.invoice
$$;

-- As in `0020_usual_terms.sql`. An invoice in the place of another is the same sale, so its price is from the day of the
-- first one. If not, correcting the customer would hide what changed since then.
create or replace function last_sale(
    p_product uuid, p_customer uuid, p_with_price boolean, p_customer_reasons text[]
) returns table (
    document_id uuid, document_number text, document_date date, saved_at timestamptz,
    vat_since timestamptz, quantity numeric,
    unit text, unit_price numeric, discount_percent numeric, tax_region text, vat_category text,
    vat_percent numeric, exemption_code text
) language sql stable as $$
    select d.id, d.document_number, d.date, d.sold_at,
        greatest(d.sold_at, (
            select max(n.saved_at) from active_notes(d.id) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where c.corrects_line = l.line_number and c.charged_vat_percent is not null
        ), (
            select max(n.saved_at) from replaced_by_this(d.id) b
                cross join lateral active_notes(b.invoice) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where c.product_id = p_product and c.charged_vat_percent is not null
        )),
        l.quantity, l.unit, l.unit_price, l.discount_percent, l.tax_region, t.vat_category,
        t.vat_percent, t.exemption_code
    from (
        select r.*, least(r.saved_at, (
                select min(b.saved_at) from replaced_by_this(r.id) b
            )) as sold_at, sum(m.lines) over (
            order by r.saved_at desc, r.series_id desc, r.number desc
            rows between unbounded preceding and 1 preceding
        ) as lines_before
        from (
            select n.id, n.document_number, n.date, n.saved_at, n.series_id, n.number
            from documents n
            where n.company_id = current_company() and n.customer_id = p_customer
            order by n.saved_at desc, n.series_id desc, n.number desc limit 200
        ) r
            cross join lateral (
                select max(s.line_number) as lines from document_lines s
                where s.company_id = current_company() and s.document_id = r.id
            ) m
    ) d
        cross join lateral (
            select s.* from document_lines s
            where s.company_id = current_company() and s.document_id = d.id
                and s.product_id = p_product and s.corrects_line is null
                and (credited_line(d.id, s.line_number, null)).returned < s.quantity
                and case when p_with_price then
                    s.unit_price > 0 and s.discount_percent < 100 and not exists (
                        select from active_notes(d.id) n
                            join document_lines c
                                on c.company_id = current_company() and c.document_id = n.id
                        where c.corrects_line = s.line_number and not c.units_returned
                            and c.charged_vat_percent is null
                    ) and not exists (
                        -- Nor one that a note had lowered before the invoice was issued again.
                        select from replaced_by_this(d.id) b
                            cross join lateral active_notes(b.invoice) n
                            join document_lines c
                                on c.company_id = current_company() and c.document_id = n.id
                        where n.id <> all(b.undone) and c.product_id = p_product
                            and not c.units_returned and c.charged_vat_percent is null
                    )
                else
                    (s.unit_price > 0 and s.discount_percent < 100) or exists (
                        select from current_tax(d.id, s.line_number, null) v
                        where v.vat_percent > 0 or v.exemption_code = any(p_customer_reasons)
                    )
                end
            order by s.line_number limit 1
        ) l
        cross join lateral current_tax(d.id, l.line_number, null) t
    where coalesce(d.lines_before, 0) < 4000 and not exists (
        select from cancellations c
        where c.company_id = current_company() and c.document_id = d.id
    )
    order by d.sold_at desc, d.saved_at desc, d.series_id desc, d.number desc limit 1
$$;
