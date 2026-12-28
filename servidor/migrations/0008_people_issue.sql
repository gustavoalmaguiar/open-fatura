-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Only a person who signed in issues and cancels documents, and the application only sees a company
-- through the session of someone who works there. If a request forgets to ask whether they do, the
-- database refuses it.

grant create on schema public to open_fatura_access;
set local role open_fatura_access;
grant execute on function current_session to open_fatura_owner;
-- Which one it is, for the log. Null without a session, and says nothing about whether it ended.
create function current_session_id() returns uuid
    language sql stable security definer set search_path = public, pg_temp as $$
    select id from sessions
    where token_hash = decode(nullif(current_setting('open_fatura.session', true), ''), 'hex')
$$;
revoke execute on function current_session_id from public;
grant execute on function current_session_id to open_fatura_owner;
reset role;
revoke create on schema public from open_fatura_access;

-- Without a session for the current company this is an error, and never null: see `current_session`.
create function session_code() returns text language sql stable
    return (current_session()).code;

-- In every table with rows of a company. It comes together with `same_company`, which stays as it is
-- (0001_tables.sql). In a subquery, it's worked out once for each query and not for each row.
--
-- Postgres only works it out when it finds a row of the company. So a query without a session is an
-- error if there is something to hide, and has no rows if there is nothing.
do $$
declare
    name text;
begin
    for name in
        select tablename from pg_policies
        where schemaname = 'public' and policyname = 'same_company'
    loop
        execute format(
            'create policy needs_a_session on %I as restrictive to open_fatura_app
             using ((select session_code()) is not null)', name
        );
    end loop;
end $$;

-- A role for someone who only reads and exports, such as an accountant. As an administrator, they could
-- also take the place of the others.
alter table memberships
    drop constraint memberships_role_check,
    add constraint memberships_role_check check (role in ('admin', 'member', 'reader'));
alter table access_codes
    drop constraint access_codes_role_check,
    add constraint access_codes_role_check check (role in ('admin', 'member', 'reader'));

-- Also an error, or a change would look like it was saved.
create function may_write() returns boolean language plpgsql stable as $$
begin
    if (current_session()).role = 'reader' then
        raise exception 'this person only reads'
            using errcode = 'insufficient_privilege', constraint = 'needs_to_write';
    end if;
    return true;
end $$;

-- In every table, except the ones that an export writes in: who did it, and that something is wrong.
-- Locking a row needs the rule to change it.
do $$
declare
    name text;
begin
    for name in
        select tablename from pg_policies
        where schemaname = 'public' and policyname = 'same_company'
            and tablename not in ('audit_log', 'integrity_failures')
    loop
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
    end loop;
end $$;

-- Whatever the account, even the owner of the tables (docs/duvidas-at.md, 1.3).
create function only_a_person() returns trigger language plpgsql as $$
begin
    perform may_write();
    if new.user_code is distinct from session_code() then
        raise exception 'only a person who is signed in can do this'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger only_a_person before insert on documents
    for each row execute function only_a_person();
create trigger only_a_person before insert on cancellations
    for each row execute function only_a_person();

-- These run with the privileges of the owner of the tables, who doesn't need a session. So they ask
-- for one before anything else.
create or replace function hold_document(p_document uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform session_code();
    perform from documents where company_id = current_company() and id = p_document
        for no key update;
end $$;

-- The same as before, but whoever cancels is the person of the session.
drop function lock_document;
create function lock_document(
    p_document uuid,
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
    perform session_code();
    perform from documents where company_id = current_company() and id = p_document
        for no key update;
    -- Again, because they may have left the company while this waited.
    select s.code, s.role = 'admin' into user_code, is_admin from current_session() s;
    stopped := exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    );
    select epoch(max(s.last_saved_at))
        into company_saved_at from series s where s.company_id = current_company();
    moment := date_trunc('second', clock_timestamp());
    now := extract(epoch from moment)::bigint;
    select to_char(moment at time zone c.time_zone, 'YYYY-MM-DD"T"HH24:MI:SS')
        into local_time from companies c where c.id = current_company();
    issued := issued_json(p_document);
end $$;
revoke execute on function lock_document from public;
grant execute on function lock_document to open_fatura_app;

-- The same as before, but nobody finds out anything without a session, not even why it's refused.
create or replace function cancel_document(p_cancellation jsonb) returns void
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
    perform session_code();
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

-- The session of each entry in the log, if there was one. Whoever writes the entry doesn't choose it.
alter table audit_log add column session_id uuid;
-- The application writes in the name of whoever is signed in, and of nobody else.
create policy only_by_whoever_asks on audit_log as restrictive for insert to open_fatura_app
    with check (user_code = (select session_code()));

-- With the privileges of its owner, because other accounts can write in the log.
create function note_session() returns trigger
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    new.session_id := current_session_id();
    return new;
end $$;
-- Whoever writes in the log doesn't need this for the trigger to run.
revoke execute on function note_session from public;
create trigger notes_session before insert on audit_log
    for each row execute function note_session();

-- `only_functions_log_the_rest` keeps the application from writing this by itself.
create function log_issue() returns trigger language plpgsql as $$
begin
    insert into audit_log (company_id, user_code, action, details) values (
        new.company_id, new.user_code, 'issued a document', jsonb_build_object('document_id', new.id)
    );
    return null;
end $$;
create trigger logs_who_issued after insert on documents
    for each row execute function log_issue();

-- The daily check reads what `Checker` in the application needs, one company at a time and without a
-- session. All it can write is that something is wrong.
grant select on series, documents, document_lines, cancellations, integrity_failures
    to open_fatura_checks;
grant select (company_id, action, document_id, details) on audit_log to open_fatura_checks;
grant insert (company_id, id, problem) on integrity_failures to open_fatura_checks;
