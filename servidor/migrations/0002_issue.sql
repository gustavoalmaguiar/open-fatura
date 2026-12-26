-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Everything that happens while a series is locked is in these functions, so that the application
-- only has to ask twice: once for the state of the series and once to save the document. The
-- signature comes in between.

-- The QR code takes 70 characters of ATCUD: this code, a hyphen and up to 19 digits. A series can't
-- change its code, so with a longer one it could never issue anything.
alter table series
    add constraint validation_code_fits_in_qr check (length(validation_code) <= 50);

-- Invoices under the cash accounting scheme for VAT have a series of their own (Decreto-Lei n.º
-- 71/2013, annex, article 6(1)). A company in the scheme also has operations outside of it, such as
-- sales to consumers (article 1(3)), so it can't belong to the company.
alter table companies drop column cash_vat;
alter table series add column cash_vat boolean not null default false;
grant insert (cash_vat) on series to open_fatura_app;
create function check_series_scheme() returns trigger language plpgsql as $$
begin
    if new.cash_vat <> old.cash_vat then
        raise exception 'the identity of a series never changes'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger keeps_its_scheme before update on series
    for each row execute function check_series_scheme();

-- A document as `Document` reads it in the application. Amounts are text, because JSON numbers
-- can lose digits on the way.
create function document_json(d documents) returns jsonb language sql stable
    return to_jsonb(d) || jsonb_build_object(
        'saved_at', extract(epoch from d.saved_at)::bigint,
        'net', d.net::text,
        'vat', d.vat::text,
        'gross', d.gross::text,
        'content_hash', encode(d.content_hash, 'hex'),
        'lines', (
            -- Never null, or a document without lines couldn't be read.
            select coalesce(jsonb_agg(
                to_jsonb(l) || jsonb_build_object(
                    'quantity', l.quantity::text,
                    'unit_price', l.unit_price::text,
                    'discount_percent', l.discount_percent::text,
                    'vat_percent', l.vat_percent::text
                )
                order by l.line_number
            ), '[]')
            from document_lines l
            where l.company_id = current_company() and l.document_id = d.id
        )
    );

-- The code of a user who is still in the company.
create function active_code(p_user uuid) returns text language sql stable
    return (
        select code from memberships
        where company_id = current_company() and user_id = p_user and removed_at is null
    );

-- A draft as `Draft` reads it in the application, with what it takes from the other tables.
create function draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'series_id', d.series_id,
            'date', d.date,
            'cash_vat', (
                select s.cash_vat from series s
                where s.company_id = current_company() and s.id = d.series_id
            ),
            'customer', (
                select to_jsonb(c) from customers c
                where c.company_id = current_company() and c.id = d.customer_id
            ),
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
                    )
                    order by l.line_number
                ), '[]')
                from draft_lines l
                where l.company_id = current_company() and l.draft_id = d.id
            )
        )
        from drafts d
        where d.company_id = current_company() and d.id = p_draft
    );

-- The same, but nobody else can change the draft or its lines until the end of the transaction.
create function lock_draft(p_draft uuid) returns jsonb language plpgsql as $$
begin
    perform from drafts where company_id = current_company() and id = p_draft for update;
    perform from draft_lines
        where company_id = current_company() and draft_id = p_draft
        order by line_number for update;
    return draft_json(p_draft);
end $$;

-- Locks a series until the end of the transaction, and reads what the next document needs. Each
-- statement in here sees what was saved until it started. A single statement would still see the
-- series as it was before waiting for the lock.
create function lock_series(
    p_series uuid,
    p_user uuid,
    out user_code text,
    out kind text,
    out code text,
    out validation_code text,
    out last_number bigint,
    out closed boolean,
    out stopped boolean,
    out now bigint,
    out local_time text,
    out company_saved_at bigint,
    out last_document jsonb,
    out signature_before_last text
) language plpgsql as $$
declare
    moment timestamptz;
begin
    select s.kind, s.code, s.validation_code, s.last_number, s.closed_at is not null
        into kind, code, validation_code, last_number, closed
        from series s
        where s.company_id = current_company() and s.id = p_series
        -- Others can still write drafts for the series.
        for no key update;
    if not found then
        return;
    end if;
    -- The user may have left the company in the meantime.
    user_code := active_code(p_user);
    -- Before the clock, or a document saved in between would seem to come from the future.
    select extract(epoch from max(s.last_saved_at))::bigint
        into company_saved_at from series s where s.company_id = current_company();
    -- Only after the lock. `now()` is the time in which the transaction started, which can be
    -- before the previous document was saved.
    moment := date_trunc('second', clock_timestamp());
    now := extract(epoch from moment)::bigint;
    select to_char(moment at time zone c.time_zone, 'YYYY-MM-DD"T"HH24:MI:SS')
        into local_time from companies c where c.id = current_company();
    stopped := exists (
        select from integrity_failures f
        where f.company_id = current_company() and f.closed_at is null
    );
    select document_json(d) into last_document
        from documents d
        where d.company_id = current_company() and d.series_id = p_series
        order by d.number desc limit 1;
    select d.signature into signature_before_last
        from documents d
        where d.company_id = current_company() and d.series_id = p_series
        order by d.number desc offset 1 limit 1;
end $$;

-- The only way in which the application can create a document. It runs with the privileges of the
-- owner of the tables, who still only sees the current company.
--
-- `serialization_failure` means that something changed after the application read it, and that it
-- can try again.
create function issue_document(p_document jsonb) returns void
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
    if document.customer_id is not null and not exists (
        select from customers
        where company_id = current_company() and id = document.customer_id
            and code = document.customer_code
            and coalesce(nif, '999999990') = document.customer_nif
            and name = document.customer_name
    ) then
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
revoke execute on function issue_document from public;
grant execute on function issue_document to open_fatura_app;
