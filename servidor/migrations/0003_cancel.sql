-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Cancelling a document. The document stays as it was, and a row in `cancellations` says that it
-- doesn't count any more.

-- Nothing could write here until now, so there are no rows without a hash.
alter table cancellations
    -- SHA-256 of the rest of the row, for the same reason as in documents.
    add column content_hash bytea not null check (length(content_hash) = 32),
    -- Portaria n.º 302/2016, annex I, 4.1.4.3.3.
    add constraint cancellations_say_why check (reason ~ '[^[:space:]]');

-- The document each record is about, if there is one. The policies would keep an index from being
-- used with the expression itself.
alter table audit_log
    add column document_id uuid generated always as ((details ->> 'document_id')::uuid) stored;

-- Without a cancellation, its document looks valid again. So each one is also in the log, with its
-- hash, and one that is deleted, changed or made up directly in the database shows.
create unique index audit_log_cancellations on audit_log (company_id, document_id)
    where action = 'cancelled a document';
-- Only `cancel_document` writes these, with the privileges of the owner of the tables.
do $$
begin
    execute format(
        'create policy only_cancelling_logs_it on audit_log as restrictive for insert
         with check (action <> ''cancelled a document'' or current_user = %L)', current_user
    );
end $$;

create function check_cancellation() returns trigger language plpgsql as $$
begin
    -- Decreto-Lei n.º 28/2019, article 11(2)(c).
    if exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    ) then
        raise exception 'the company is stopped' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger only_when_intact before insert on cancellations
    for each row execute function check_cancellation();

-- In seconds since 1970. Null for infinity, which only gets there if someone puts it there. An error
-- would keep the application from telling that the row was changed.
create function epoch(moment timestamptz) returns bigint language sql stable
    return case when isfinite(moment) then extract(epoch from moment)::bigint end;

-- The same as before, except for that.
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
                    'vat_percent', l.vat_percent::text
                )
                order by l.line_number
            ), '[]')
            from document_lines l
            where l.company_id = current_company() and l.document_id = d.id
        )
    );

-- A cancellation as `Cancellation` reads it in the application.
create function cancellation_json(c cancellations) returns jsonb language sql stable
    return to_jsonb(c) || jsonb_build_object(
        'saved_at', epoch(c.saved_at),
        'content_hash', encode(c.content_hash, 'hex')
    );

-- The hash that the log has for a cancelled document. Null if the log doesn't say that it was
-- cancelled, and empty if it does, but without a hash.
create function logged_cancellation(p_document uuid) returns text language sql stable
    return (
        select coalesce(details ->> 'content_hash', '') from audit_log
        where company_id = current_company() and document_id = p_document
            and action = 'cancelled a document'
    );

-- A document with its cancellation, and what's needed to check both.
create function issued_json(p_document uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'document', document_json(d),
            'previous_signature', (
                select p.signature from documents p
                where p.company_id = current_company() and p.series_id = d.series_id
                    -- Worked out apart, or Postgres would only compare it after reading every
                    -- document. The policies come first, and a subtraction isn't leakproof.
                    and p.number = (select d.number - 1)
            ),
            'cancellation', (
                select cancellation_json(c) from cancellations c
                where c.company_id = current_company() and c.document_id = d.id
            ),
            'logged_cancellation', logged_cancellation(d.id)
        )
        from documents d
        where d.company_id = current_company() and d.id = p_document
    );

-- Locks a document until the end of the transaction, and reads what cancelling it needs. Whoever
-- wants to cancel the same document waits here. As in `lock_series`, each statement sees what was
-- saved until it started, and the clock comes after the lock.
--
-- It runs with the privileges of the owner of the tables, because locking a row needs the privilege
-- to change it. Nobody can really change it, and the owner still only sees the current company.
create function lock_document(
    p_document uuid,
    p_user uuid,
    out user_code text,
    out is_admin boolean,
    out stopped boolean,
    out now bigint,
    out local_time text,
    out company_saved_at bigint,
    out issued jsonb
) language plpgsql security definer set search_path = public, pg_temp as $$
declare
    moment timestamptz;
begin
    perform from documents where company_id = current_company() and id = p_document
        for no key update;
    user_code := active_code(p_user);
    is_admin := exists (
        select from memberships
        where company_id = current_company() and user_id = p_user and role = 'admin'
    );
    stopped := exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    );
    select extract(epoch from max(s.last_saved_at))::bigint
        into company_saved_at from series s where s.company_id = current_company();
    moment := date_trunc('second', clock_timestamp());
    now := extract(epoch from moment)::bigint;
    select to_char(moment at time zone c.time_zone, 'YYYY-MM-DD"T"HH24:MI:SS')
        into local_time from companies c where c.id = current_company();
    issued := issued_json(p_document);
end $$;

-- The only way in which the application can cancel a document.
create function cancel_document(p_cancellation jsonb) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    cancellation cancellations := jsonb_populate_record(
        null::cancellations,
        p_cancellation || jsonb_build_object(
            'company_id', company,
            'saved_at', to_timestamp((p_cancellation ->> 'saved_at')::bigint),
            'content_hash', '\x' || (p_cancellation ->> 'content_hash')
        )
    );
begin
    if cancellation.saved_at not between date_trunc('second', transaction_timestamp())
        and clock_timestamp()
    then
        raise exception 'the time isn''t the one of this transaction'
            using errcode = 'restrict_violation';
    end if;
    if not exists (
        select from memberships
        where company_id = current_company() and code = cancellation.user_code
            and role = 'admin' and removed_at is null
    ) then
        raise exception 'only an administrator can cancel a document'
            using errcode = 'restrict_violation';
    end if;
    insert into cancellations select cancellation.*;
    -- The original can't stay with the customer (AT, frequently asked question 2764).
    insert into audit_log (company_id, user_code, action, details)
        values (company, cancellation.user_code, 'cancelled a document', jsonb_build_object(
            'document_id', cancellation.document_id,
            'content_hash', encode(cancellation.content_hash, 'hex'),
            'confirmed', 'the customer doesn''t have the original'
        ));
end $$;

revoke execute on function lock_document, cancel_document from public;
grant execute on function lock_document, cancel_document to open_fatura_app;
