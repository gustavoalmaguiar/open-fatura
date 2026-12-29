-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A copy that was put back doesn't know what was issued after it, and its series would repeat those numbers. After
-- putting one back, the series in use are closed and there are new ones (Despacho n.º 8632/2014, 2.5.1), and the
-- program keeps how many times it happened (3.1.3).

-- One row, with what only this database can say about itself. Putting back a copy writes the row again, so another
-- transaction wrote it. A database made from another one has another identifier, and recovering the files of a whole
-- server starts another timeline. A copy of the files that starts as if nothing happened isn't noticed.
--
-- No migration can change this table after there is a row, because writing it again looks like a copy.
create table this_database (
    only_one boolean primary key default true check (only_one),
    written_by xid not null,
    database oid not null,
    itself oid not null,
    timeline bigint not null
);
alter table this_database enable row level security;
alter table this_database force row level security;
create policy only_the_owner on this_database to open_fatura_owner using (true);

-- As it's written in the name of the log files, which change as soon as another one starts.
create function current_timeline() returns bigint language sql stable
    return ('x' || substr(pg_walfile_name(pg_current_wal_lsn()), 1, 8))::bit(32)::bigint;

create function is_same_database() returns boolean
    language sql stable security definer set search_path = public, pg_temp as $$
    select exists (
        select from this_database t
        where t.xmin = t.written_by
            and t.database = (select oid from pg_database where datname = current_database())
            and t.itself = 'public.this_database'::regclass
            -- A new one is always higher. Only `pg_upgrade` starts again from 1, and it puts nothing back.
            and t.timeline >= current_timeline()
    )
$$;

-- Never from a trigger: whoever puts back only the rows would find that this one was already right.
create function know_this_database() returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    insert into this_database (written_by, database, itself, timeline)
        select pg_current_xact_id()::xid, oid, 'public.this_database'::regclass, current_timeline()
        from pg_database where datname = current_database()
        on conflict (only_one) do update set
            written_by = excluded.written_by, database = excluded.database, itself = excluded.itself,
            timeline = excluded.timeline;
    -- Inside of a savepoint, the row would have the number of that part and not of the whole transaction.
    if not is_same_database() then
        raise exception 'this can''t run inside of another block' using errcode = 'restrict_violation';
    end if;
end $$;

-- After `pg_upgrade`, or the next recovery could have the same number and nobody would notice it.
create function keep_lower_timeline() returns boolean
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    if is_same_database() and (select timeline > current_timeline() from this_database) then
        perform know_this_database();
    end if;
    return is_same_database();
end $$;
revoke execute on function
    current_timeline, is_same_database, know_this_database, keep_lower_timeline from public;
grant execute on function is_same_database to open_fatura_checks, open_fatura_access;
grant execute on function keep_lower_timeline to open_fatura_checks;
grant execute on function know_this_database to open_fatura_access;

-- Whatever the account, and also in a connection that was open before.
create function refuse_in_a_copy() returns trigger language plpgsql as $$
begin
    if not is_same_database() then
        raise exception 'this database is a copy that was put back'
            using errcode = 'restrict_violation', constraint = 'restored_copy';
    end if;
    return new;
end $$;
do $$
declare
    name text;
begin
    foreach name in array array[
        'documents', 'cancellations', 'receipts', 'receipt_cancellations'
    ] loop
        execute format(
            'create trigger not_in_a_copy before insert on %I
             for each row execute function refuse_in_a_copy()', name
        );
    end loop;
end $$;

-- It was already here when the copy was made, and may have been issued after that. Someone has to say that it wasn't.
alter table drafts add column is_from_a_copy boolean not null default false;

-- As in `0011_drafts.sql`. When it was last changed is the best way of telling if it was already issued, so marking it
-- isn't a change. And nobody takes the mark away.
create or replace function check_draft_change() returns trigger language plpgsql as $$
begin
    if (new.company_id, new.id, new.created_at, new.created_by, new.created_by_kind)
        is distinct from
        (old.company_id, old.id, old.created_at, old.created_by, old.created_by_kind)
        or (old.is_from_a_copy and not new.is_from_a_copy)
    then
        raise exception 'where a draft came from never changes'
            using errcode = 'restrict_violation';
    end if;
    if new.is_from_a_copy and not old.is_from_a_copy
        and to_jsonb(new) - 'is_from_a_copy' = to_jsonb(old) - 'is_from_a_copy'
    then
        return new;
    end if;
    new.revision := old.revision + 1;
    new.changed_at := clock_timestamp();
    return new;
end $$;

create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt', 'confirmed a draft from a copy'
    );

-- Nobody comes in, not even to look: the copy brings back who left and the old passwords.
create trigger not_in_a_copy before insert on sessions
    for each row execute function refuse_in_a_copy();

create table restorations (
    company_id uuid not null references companies,
    -- Also counts the ones that this copy doesn't know, if someone kept them outside.
    number integer not null check (number > 0),
    at timestamptz not null default clock_timestamp(),
    -- Who did it, as they wrote it. They have no account here.
    done_by text not null check (length(done_by) between 1 and 100),
    -- The series that were closed, with the last number that this copy knows. It may not be the last one issued.
    series jsonb not null check (jsonb_typeof(series) = 'array'),
    primary key (company_id, number)
);
alter table restorations enable row level security;
alter table restorations force row level security;
create policy same_company on restorations using (company_id = current_company());
create policy needs_a_session on restorations as restrictive to open_fatura_app
    using ((select session_code()) is not null);
create trigger never_changes before update or delete on restorations
    for each row execute function refuse_change();
create trigger never_emptied before truncate on restorations
    for each statement execute function refuse_change();
-- The AT can ask for them, and then so can whoever administers the company.
grant select on restorations to open_fatura_app, open_fatura_checks;
-- As in `0022_other_companies.sql`.
grant select (company_id) on restorations to open_fatura_access;
do $$
begin
    execute format(
        'create policy counts_other_companies on restorations for select to %I using (true)',
        'open_fatura_access'
    );
end $$;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- As in `0007_access.sql`, and the ones that the copy brings back don't work.
create or replace function live_session(p_session bytea)
    returns table (id uuid, user_id uuid, login text, must_change boolean) language sql stable as $$
    select s.id, s.user_id, i.login, i.must_change
    from sessions s join sign_ins i on i.user_id = s.user_id
    where s.token_hash = p_session and s.ended_at is null and s.ends_at > now()
        and is_same_database()
$$;

-- The copy has the old passwords, and brings back whoever had left. Nobody comes in with what they had: one
-- administrator gets a code, and gives the others theirs.
create function start_access_again(p_company uuid, p_admin text, p_code bytea) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    person uuid;
begin
    select i.user_id into person
        from sign_ins i join memberships m on m.user_id = i.user_id
        where i.login = lower(p_admin) and m.company_id = p_company
            and m.role = 'admin' and m.removed_at is null
        for update of i;
    if not found then
        raise exception 'no administrator signs in with this name'
            using errcode = 'restrict_violation', constraint = 'access_of_a_login';
    end if;
    update sign_ins set password_hash = null where password_hash is not null;
    delete from access_codes where used_at is null;
    update sessions set ended_at = now() where ended_at is null and ends_at > now();
    insert into access_codes (code_hash, user_id, ends_at)
        values (p_code, person, now() + interval '24 hours');
    perform log_person(person, 'offered a code to recover the access');
end $$;

-- As in `0007_access.sql`, and from then on this database knows itself.
create or replace function create_company(
    p_nif text, p_company_name text, p_address text, p_city text, p_postal_code text,
    p_time_zone text, p_code bytea, p_member_code text, p_name text
) returns uuid language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := uuidv7();
begin
    insert into companies (id, nif, name, address, city, postal_code, time_zone) values (
        company, p_nif, p_company_name, p_address, p_city, p_postal_code, p_time_zone
    );
    perform log_access(company, null, 'created the company', '{}');
    perform invite_administrator(company, p_code, p_member_code, p_name);
    perform know_this_database();
    return company;
end $$;

-- A company from before this migration. Not in a copy that is being put back: `use_restored_copy` says so, and an old
-- one would look right without anyone closing its series.
do $$
begin
    if exists (select from companies)
        and current_setting('open_fatura.is_a_copy', true) is distinct from 'yes'
    then
        perform know_this_database();
    end if;
end $$;

-- As in `0022_other_companies.sql`, with the table of this migration.
create or replace function rows_of_other_companies() returns table (table_name text, how_many bigint)
    language sql stable security definer set search_path = public, pg_temp as $$
    select name, count(*) from (
        select 'series' as name, company_id from series
        union all select 'documents', company_id from documents
        union all select 'document_lines', company_id from document_lines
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

-- What the migrations write by themselves. A copy without it isn't whole.
create function has_first_rows() returns boolean
    language sql stable security definer set search_path = public, pg_temp as $$
    select count(*) = 1 from made_up_salts
$$;

revoke execute on function start_access_again, has_first_rows from public;
grant execute on function start_access_again, has_first_rows to open_fatura_owner;

reset role;
revoke create on schema public from open_fatura_access;
