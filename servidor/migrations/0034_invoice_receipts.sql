-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An invoice-receipt (`FR`) is an invoice that says that it was paid. It has the payments and what the customer withheld,
-- as a receipt does, and the database checks again that they are all of it and of the day of the sale (AT, frequently
-- asked questions 5813 and 5855; docs/duvidas-at.md, 5.24 and 5.25).

-- Only `true`, and only in an invoice-receipt. The others don't have it, and neither does their hash.
alter table documents add column waives_withholding boolean check (waives_withholding);

create table document_payments (
    company_id uuid not null,
    document_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `PaymentMechanism` in SAF-T (Portaria n.º 302/2016, annex I, 4.1.4.20.6.1).
    mechanism text not null check (mechanism in (
        'CC', 'CD', 'CH', 'CI', 'CO', 'CS', 'DE', 'LC', 'MB', 'NU', 'OU', 'PR', 'TB', 'TR'
    )),
    amount numeric not null check (amount > 0 and amount < 'infinity' and scale(amount) = 2),
    date date not null check (date between '2000-01-01' and '9999-12-31'),
    primary key (company_id, document_id, line_number),
    foreign key (company_id, document_id) references documents
);

create table document_withholdings (
    company_id uuid not null,
    document_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `WithholdingTaxType` in SAF-T (4.1.4.21.1).
    kind text not null check (kind in ('IRS', 'IRC', 'IS')),
    description text not null check (length(description) <= 60 and description ~ '[^[:space:]]'),
    amount numeric not null check (amount > 0 and amount < 'infinity' and scale(amount) = 2),
    primary key (company_id, document_id, line_number),
    foreign key (company_id, document_id) references documents
);

-- As `documents_of_customer`, to see if the same money is already in a receipt.
create index receipts_of_customer on receipts
    (company_id, customer_id, saved_at desc, series_id desc, number desc)
    where customer_id is not null;

create function refuse_later_payments() returns trigger language plpgsql as $$
begin
    if exists (
        select from added
        where not exists (
            select from documents
            where company_id = current_company()
                and id = added.document_id
                and xmin = pg_current_xact_id()::xid
        )
    ) then
        raise exception 'issued documents don''t take new payments'
            using errcode = 'restrict_violation';
    end if;
    return null;
end $$;

-- The same rules as in the other tables of a company with what never changes.
do $$
declare
    name text;
begin
    foreach name in array array['document_payments', 'document_withholdings'] loop
        execute format('alter table %I enable row level security', name);
        execute format('alter table %I force row level security', name);
        execute format(
            'create policy same_company on %I using (company_id = current_company())', name
        );
        execute format(
            'create policy needs_a_session on %I as restrictive to open_fatura_app
             using ((select session_code()) is not null)', name
        );
        execute format(
            'create policy readers_dont_add on %I as restrictive for insert to open_fatura_app
             with check ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_change on %I as restrictive for update to open_fatura_app
             using ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_delete on %I as restrictive for delete to open_fatura_app
             using ((select may_write()))', name
        );
        execute format(
            'create trigger never_changes before update or delete on %I
             for each row execute function refuse_change()', name
        );
        execute format(
            'create trigger never_emptied before truncate on %I
             for each statement execute function refuse_change()', name
        );
        execute format(
            'create trigger only_with_its_document after insert on %I
             referencing new table as added
             for each statement execute function refuse_later_payments()', name
        );
        execute format('grant select on %I to open_fatura_app, open_fatura_checks', name);
    end loop;
end $$;

-- At the end of the transaction, when the document has everything. The application checks it before, and this is for
-- whatever saves a document in another way.
create function check_paid() returns trigger language plpgsql as $$
declare
    is_receipt boolean := split_part(new.document_number, ' ', 1) = 'FR';
    paid numeric;
    withheld numeric;
begin
    -- This runs at the end, and by then the transaction could say that it's of another company. The rows of this one
    -- would be hidden, and nothing would be missing.
    if new.company_id is distinct from current_company() then
        raise exception 'the document is of another company' using errcode = 'restrict_violation';
    end if;
    select sum(p.amount) into paid from document_payments p
        where p.company_id = new.company_id and p.document_id = new.id;
    select sum(w.amount) into withheld from document_withholdings w
        where w.company_id = new.company_id and w.document_id = new.id;
    if not is_receipt and num_nonnulls(paid, withheld, new.waives_withholding) > 0 then
        raise exception 'only an invoice-receipt says how it was paid'
            using errcode = 'restrict_violation';
    end if;
    if not is_receipt then
        return null;
    end if;
    if paid is null or paid + coalesce(withheld, 0) <> new.gross then
        raise exception 'an invoice-receipt was paid in full' using errcode = 'restrict_violation';
    end if;
    if new.cash_vat then
        raise exception 'there are no invoice-receipts with cash VAT yet'
            using errcode = 'restrict_violation';
    end if;
    if exists (
        select from document_payments p
        where p.company_id = new.company_id and p.document_id = new.id and (
            p.date > new.date or p.date > new.system_entry_date::date or exists (
                select from document_lines l
                where l.company_id = new.company_id and l.document_id = new.id
                    and l.tax_point_date <> p.date
            )
        )
    ) then
        raise exception 'the sale and the payment of an invoice-receipt are of the same day'
            using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create constraint trigger says_how_it_was_paid after insert on documents
    deferrable initially deferred for each row execute function check_paid();

-- The same as before, with what was paid. Someone could also have put a payment in a document that has none, so every
-- document looks.
create or replace function document_json(d documents) returns jsonb language sql stable
    return to_jsonb(d) || jsonb_build_object(
        'saved_at', epoch(d.saved_at),
        'net', d.net::text,
        'vat', d.vat::text,
        'gross', d.gross::text,
        'content_hash', encode(d.content_hash, 'hex'),
        'lines', (
            select coalesce(jsonb_agg(
                to_jsonb(l) || jsonb_build_object(
                    'quantity', l.quantity::text,
                    'unit_price', l.unit_price::text,
                    'discount_percent', l.discount_percent::text,
                    'vat_percent', l.vat_percent::text,
                    'charged_vat_percent', l.charged_vat_percent::text,
                    'vat_base', l.vat_base::text,
                    'charged_vat', l.charged_vat::text,
                    'due_vat', l.due_vat::text
                )
                order by l.line_number
            ), '[]')
            from document_lines l
            where l.company_id = current_company() and l.document_id = d.id
        ),
        'payments', (
            select coalesce(jsonb_agg(
                jsonb_build_object('mechanism', p.mechanism, 'amount', p.amount::text, 'date', p.date)
                order by p.line_number
            ), '[]')
            from document_payments p
            where p.company_id = current_company() and p.document_id = d.id
        ),
        'withholdings', (
            select coalesce(jsonb_agg(
                jsonb_build_object('kind', w.kind, 'description', w.description,
                    'amount', w.amount::text)
                order by w.line_number
            ), '[]')
            from document_withholdings w
            where w.company_id = current_company() and w.document_id = d.id
        )
    );

-- The same as before, with the payments and what was withheld.
create or replace function issue_document(p_document jsonb, p_public_key bytea) returns void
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
    perform session_code();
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
    insert into document_payments (company_id, document_id, line_number, mechanism, amount, date)
        select company, document.id, p.line_number, p.mechanism, p.amount, p.date
        from rows from (
            jsonb_to_recordset(coalesce(p_document -> 'payments', '[]'))
                as (mechanism text, amount numeric, date date)
        ) with ordinality as p(mechanism, amount, date, line_number);
    insert into document_withholdings
            (company_id, document_id, line_number, kind, description, amount)
        select company, document.id, w.line_number, w.kind, w.description, w.amount
        from rows from (
            jsonb_to_recordset(coalesce(p_document -> 'withholdings', '[]'))
                as (kind text, description text, amount numeric)
        ) with ordinality as w(kind, description, amount, line_number);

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
    -- Nothing here waits for anyone else after this one, so two documents never wait for each other.
    perform claim_key(document.key_version, p_public_key);
end $$;

-- The same as before, but an invoice-receipt settled itself. The notes over it are as the ones over an invoice.
create or replace function document_balance(
    p_document uuid,
    p_except uuid default null,
    out total numeric,
    out credited numeric,
    out settled numeric,
    out outstanding numeric,
    out to_return numeric
) returns setof record language plpgsql stable rows 1 as $$
declare
    -- The invoice first, and then the corrections, from the first one on.
    parts uuid[];
    unpaid numeric[];
    place integer;
    note record;
    part numeric;
    rest numeric;
    left_over numeric := 0.00;
begin
    select array_agg(p.id order by p.came_after, p.id), array_agg(p.unpaid order by p.came_after, p.id),
            max(p.gross) filter (where p.id = p_document),
            max(p.settled) filter (where p.id = p_document)
        into parts, unpaid, total, settled
        from (
            select d.id, d.gross, r.settled, d.gross - r.settled as unpaid, case
                when d.document_number ~ '^F[TR] ' then -1
                -- Only the other corrections. The list also has notes that were cancelled afterwards.
                else (
                    select count(distinct o.id)
                    from document_lines l
                        join settled_together(p_document) o
                            on o.document_number = any(l.corrects_after)
                    where l.company_id = current_company() and l.document_id = d.id
                )
            end as came_after
            from settled_together(p_document) d, lateral (
                select coalesce(sum(l.amount), 0.00)
                    + case when d.document_number ~ '^FR ' then d.gross else 0.00 end as settled
                from active_receipt_lines(d.id) l
                where l.receipt_id is distinct from p_except
            ) r
        ) p;
    if parts is null then
        return;
    end if;
    place := array_position(parts, p_document);
    -- In any order. Each one takes first from the last correction that it can be for, so what is left in the
    -- end is always the same.
    for note in
        select n.gross, c.can_be_for from active_notes(parts[1]) n, lateral (
            select array(
                select not exists (
                    select from document_lines l
                    where l.company_id = current_company() and l.document_id = p.id
                        and n.document_number = any(l.corrects_after)
                )
                from unnest(parts) with ordinality as p(id, place)
                order by p.place
            ) as can_be_for
        ) c
        where is_credit_note(n.document_number)
    loop
        rest := note.gross;
        for p in reverse cardinality(parts)..1 loop
            if note.can_be_for[p] then
                part := least(rest, unpaid[p]);
                unpaid[p] := unpaid[p] - part;
                rest := rest - part;
            end if;
        end loop;
        left_over := left_over + rest;
    end loop;
    outstanding := unpaid[place];
    to_return := case when place = 1 then left_over else 0.00 end;
    credited := total - settled - outstanding + to_return;
    return next;
end $$;

-- The same as before: what the notes correct first, so that two people never wait for each other.
create or replace function hold_settled(p_documents uuid[]) returns void language plpgsql as $$
begin
    -- The list first. With an `or`, Postgres would read every document of the company.
    perform hold_document(d.id) from (
        select d.id from documents d
        where d.company_id = current_company() and d.id = any(array(
            select unnest(p_documents)
            union
            select l.corrects_document_id from document_lines l
            where l.company_id = current_company() and l.document_id = any(p_documents)
        ))
        order by d.document_number !~ '^F[TR] ', d.id
    ) d;
end $$;

-- The same as before, but nobody can say yet how the one in the place of an invoice-receipt was paid.
create or replace function check_replacement(new_invoice documents) returns void language plpgsql as $$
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
        or split_part(wrong.document_number, ' ', 1) not in ('FT', 'FS')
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

-- What someone confirms before issuing one.
create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt', 'confirmed a draft from a copy',
        'confirmed the totals of a duplicate', 'confirmed a series that the copy doesn''t know',
        'confirmed an invoice-receipt after the day of the payment',
        'confirmed that an invoice wasn''t the one that was paid', 'confirmed a repeated payment'
    );

-- As in `0026_restored_copies.sql`, with the tables of this migration. Only the company of each row, and of any company.
do $$
declare
    name text;
begin
    foreach name in array array['document_payments', 'document_withholdings'] loop
        execute format('grant select (company_id) on %I to open_fatura_access', name);
        execute format(
            'create policy counts_other_companies on %I for select to %I using (true)',
            name, 'open_fatura_access'
        );
    end loop;
end $$;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;
create or replace function rows_of_other_companies() returns table (table_name text, how_many bigint)
    language sql stable security definer set search_path = public, pg_temp as $$
    select name, count(*) from (
        select 'series' as name, company_id from series
        union all select 'documents', company_id from documents
        union all select 'document_lines', company_id from document_lines
        union all select 'document_payments', company_id from document_payments
        union all select 'document_withholdings', company_id from document_withholdings
        union all select 'cancellations', company_id from cancellations
        union all select 'receipts', company_id from receipts
        union all select 'receipt_lines', company_id from receipt_lines
        union all select 'receipt_payments', company_id from receipt_payments
        union all select 'receipt_withholdings', company_id from receipt_withholdings
        union all select 'receipt_cancellations', company_id from receipt_cancellations
        union all select 'audit_log', company_id from audit_log
        union all select 'integrity_failures', company_id from integrity_failures
        union all select 'restorations', company_id from restorations
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;

reset role;
revoke create on schema public from open_fatura_access;
