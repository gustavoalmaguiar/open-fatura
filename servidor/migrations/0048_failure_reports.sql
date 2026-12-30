-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The technical report that lets a company issue again (Decreto-Lei n.º 28/2019, article 11(2)(c)), as whoever makes the
-- program signed it. It's of one company, and names the failures that it answers. The law doesn't say how to keep it: that
-- is our choice.
--
-- A failure is closed by one of them, and another one can come later, if the AT asks for more. That one is only added here,
-- and changes nothing in the failure.
create table failure_reports (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    at timestamptz not null default clock_timestamp(),
    -- Who brought it, as they wrote it. They have no account here. What counts as a space depends on the collation.
    done_by text not null check (length(done_by) <= 100 and done_by collate pg_c_utf8 ~ '\S'),
    failures uuid[] not null check (cardinality(failures) > 0),
    -- The bytes that were signed. `text`, because `jsonb` changes them.
    statement text not null check (statement <> ''),
    signature bytea not null check (octet_length(signature) > 0),
    -- The SHA-256 of the public key that it was checked with. It isn't one of the keys of the documents.
    key_hash text not null check (key_hash ~ '^[0-9a-f]{64}$'),
    primary key (company_id, id),
    -- The same one again is the same report.
    unique (company_id, signature)
);
alter table failure_reports enable row level security;
alter table failure_reports force row level security;
create policy same_company on failure_reports using (company_id = current_company());
create policy needs_a_session on failure_reports as restrictive to open_fatura_app
    using ((select session_code()) is not null);
create trigger never_changes before update or delete on failure_reports
    for each row execute function refuse_change();
create trigger never_emptied before truncate on failure_reports
    for each statement execute function refuse_change();
-- The same accounts as in `restorations`. Only the owner of the tables adds one.
grant select on failure_reports to open_fatura_app, open_fatura_checks;
grant select (company_id) on failure_reports to open_fatura_access;
do $$
begin
    execute format(
        'create policy counts_other_companies on failure_reports for select to %I using (true)',
        'open_fatura_access'
    );
end $$;

create function check_failure_report() returns trigger language plpgsql set search_path = public, pg_temp as $$
begin
    -- One that is null isn't there either.
    if exists (
        select from unnest(new.failures) as it where not exists (
            select from integrity_failures f where f.company_id = new.company_id and f.id = it
        )
    ) then
        raise exception 'a report is about failures of its company' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger is_about_failures before insert on failure_reports
    for each row execute function check_failure_report();

-- Whoever closes a failure by hand, with the text of the report, goes on as before. The ones from before have neither.
alter table integrity_failures
    add column closed_by text check (length(closed_by) <= 100 and closed_by collate pg_c_utf8 ~ '\S'),
    add column closing_report uuid,
    add foreign key (company_id, closing_report) references failure_reports,
    add constraint only_closed_by_someone check (closed_by is null or closed_at is not null),
    add constraint a_report_is_brought_by_someone check (closing_report is null or closed_by is not null);

-- The same as in `0042_closed_failures.sql`, and the two new columns are also of closing it.
create or replace function keep_failure() returns trigger language plpgsql set search_path = public, pg_temp as $$
declare
    of_closing constant text[] := '{closed_at,report,closed_by,closing_report}';
begin
    -- Any other column, also the ones that don't exist yet.
    if old.closed_at is not null or new.closed_at is null
        or to_jsonb(new) - of_closing is distinct from to_jsonb(old) - of_closing
    then
        raise exception 'a failure only changes once, to be closed' using errcode = 'restrict_violation';
    end if;
    -- Nobody could write it later. What counts as a space depends on the collation.
    if new.report collate pg_c_utf8 !~ '\S' then
        raise exception 'a failure is only closed with a report' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;

-- Also of one that is written already closed.
create function check_closing_report() returns trigger language plpgsql set search_path = public, pg_temp as $$
begin
    if new.closing_report is not null and not exists (
        select from failure_reports r
        where r.company_id = new.company_id and r.id = new.closing_report and new.id = any(r.failures)
    ) then
        raise exception 'a failure is closed by a report about it' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger is_its_report before insert or update on integrity_failures
    for each row execute function check_closing_report();

-- The same as before, with the table of this migration.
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
        union all select 'document_sheets', company_id from document_sheets
        union all select 'cancellations', company_id from cancellations
        union all select 'customer_emails', company_id from customer_emails
        union all select 'receipts', company_id from receipts
        union all select 'receipt_lines', company_id from receipt_lines
        union all select 'receipt_payments', company_id from receipt_payments
        union all select 'receipt_withholdings', company_id from receipt_withholdings
        union all select 'receipt_sheets', company_id from receipt_sheets
        union all select 'series_before_sheets', company_id from series_before_sheets
        union all select 'receipt_cancellations', company_id from receipt_cancellations
        union all select 'audit_log', company_id from audit_log
        union all select 'integrity_failures', company_id from integrity_failures
        union all select 'sent_emails', company_id from sent_emails
        union all select 'restorations', company_id from restorations
        union all select 'failure_reports', company_id from failure_reports
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;

reset role;
revoke create on schema public from open_fatura_access;
