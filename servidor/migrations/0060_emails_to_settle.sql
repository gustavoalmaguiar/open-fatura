-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Lists the emails that failed and the mistakes, and keeps which ones someone settled without sending another.

-- `Issuer::list_emails` only uses it if its condition has these words.
create index sent_emails_to_settle on sent_emails (company_id, at desc, id desc)
    where outcome is distinct from 'accepted' or mistake_at is not null;

create table settled_emails (
    company_id uuid not null,
    email_id uuid not null,
    what text not null check (what in ('customer_has_it', 'mistake_handled')),
    -- `sent_emails.marks` by then. With another mark, this row doesn't count for `mistake_handled`.
    marks integer not null,
    user_code text not null,
    at timestamptz not null,
    primary key (company_id, email_id, what, marks),
    foreign key (company_id, email_id) references sent_emails
);

-- The same rules as in the other tables of a company with what never changes.
alter table settled_emails enable row level security;
alter table settled_emails force row level security;
create policy same_company on settled_emails using (company_id = current_company());
create policy needs_a_session on settled_emails as restrictive to open_fatura_app
    using ((select session_code()) is not null);
create policy readers_dont_add on settled_emails as restrictive for insert to open_fatura_app
    with check ((select may_write()));
create policy readers_dont_change on settled_emails as restrictive for update to open_fatura_app
    using ((select may_write()));
create policy readers_dont_delete on settled_emails as restrictive for delete to open_fatura_app
    using ((select may_write()));
create trigger never_changes before update or delete on settled_emails
    for each row execute function refuse_change();
create trigger never_emptied before truncate on settled_emails
    for each statement execute function refuse_change();
grant select, insert (company_id, email_id, what) on settled_emails to open_fatura_app;
grant select (company_id) on settled_emails to open_fatura_access;
do $$
begin
    execute format(
        'create policy counts_other_companies on settled_emails for select to %I using (true)',
        'open_fatura_access'
    );
end $$;

-- Refuses it for an email with nothing to settle, and fills in who and when.
create function follow_the_rules_of_settling() returns trigger
    language plpgsql set search_path = public, pg_temp as $$
declare
    sent sent_emails;
begin
    select * into sent from sent_emails where company_id = new.company_id and id = new.email_id for no key update;
    if new.what = 'mistake_handled' then
        if (current_session()).role is distinct from 'admin' then
            raise exception 'only an administrator says it'
                using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
        end if;
        if sent.mistake_at is null then
            raise exception 'it isn''t a mistake'
                using errcode = 'check_violation', constraint = 'nothing_to_settle';
        end if;
    elsif sent.mistake_at is null and sent.outcome = 'accepted' or waits_for_an_answer(sent.outcome, sent.at)
        or sent.mistake_at is not null and (
            select s.marks from settled_emails s where s.company_id = new.company_id and s.email_id = new.email_id
                and s.what = 'mistake_handled' and s.marks = sent.marks
        ) is null
    then
        raise exception 'nobody is waiting for it'
            using errcode = 'check_violation', constraint = 'nothing_to_settle';
    end if;
    new.marks := sent.marks;
    new.user_code := session_code();
    new.at := clock_timestamp();
    return new;
end $$;
create trigger follows_the_rules before insert on settled_emails
    for each row execute function follow_the_rules_of_settling();

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- As in `0048_failure_reports.sql`, with this table.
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
        union all select 'settled_emails', company_id from settled_emails
        union all select 'restorations', company_id from restorations
        union all select 'failure_reports', company_id from failure_reports
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;

reset role;
revoke create on schema public from open_fatura_access;

-- As `0052_tables_version.sql` asks of every migration.
create or replace function tables_version() returns bigint language sql immutable as 'select 60::bigint';
