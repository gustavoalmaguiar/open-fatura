-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Where a customer receives documents by email, and whether they accepted it (Código do IVA, article 36(10), and
-- Decreto-Lei n.º 28/2019, article 12(1)). The agreements have to be up to date and available to the AT (article 14), so
-- each change is a new row, and none ever changes or goes away. The last one is what counts.
--
-- It isn't in `customers` because drafts copy the whole row, and an address can't end up in a document or in its hash.

create table customer_emails (
    company_id uuid not null,
    customer_id uuid not null,
    revision bigint not null check (revision > 0),
    -- Null from when someone took it away. The application says what is wrong with an address, and this only keeps out what
    -- could add another recipient or another header to a message.
    email text check (
        length(email) <= 254
        and email ~ '^[A-Za-z0-9.!#$%&''*+/=?^_`{|}~-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$'
    ),
    -- How they accepted. Null if they didn't, or from when they took it back.
    accepted_by text check (accepted_by in ('word', 'writing', 'contract')),
    -- Nobody can say that it was someone else, or at another time.
    user_code text not null,
    at timestamptz not null,
    -- How many times a copy of the database had been put back.
    restoration integer not null,
    primary key (company_id, customer_id, revision),
    foreign key (company_id, customer_id) references customers,
    constraint only_with_an_address check (email is not null or accepted_by is null)
);

alter table customer_emails enable row level security;
alter table customer_emails force row level security;
create policy same_company on customer_emails using (company_id = current_company());
create policy needs_a_session on customer_emails as restrictive to open_fatura_app
    using ((select session_code()) is not null);
create policy readers_dont_add on customer_emails as restrictive for insert to open_fatura_app
    with check ((select may_write()));
create policy readers_dont_change on customer_emails as restrictive for update to open_fatura_app
    using ((select may_write()));
create policy readers_dont_delete on customer_emails as restrictive for delete to open_fatura_app
    using ((select may_write()));
create trigger never_changes before update or delete on customer_emails
    for each row execute function refuse_change();
create trigger never_emptied before truncate on customer_emails
    for each statement execute function refuse_change();
grant select on customer_emails to open_fatura_app;
grant insert (company_id, customer_id, revision, email, accepted_by) on customer_emails to open_fatura_app;

create function last_restoration() returns integer language sql stable as $$
    select coalesce(max(number), 0) from restorations where company_id = current_company()
$$;

-- One after the other, or the history would have holes that nobody could explain.
create function follow_the_last_email() returns trigger language plpgsql as $$
begin
    new.user_code := session_code();
    new.at := clock_timestamp();
    new.restoration := last_restoration();
    if new.revision <> 1 + coalesce((
        select max(revision) from customer_emails
        where company_id = new.company_id and customer_id = new.customer_id
    ), 0) then
        raise exception 'the changes of an email come one after the other' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger comes_after_the_last before insert on customer_emails
    for each row execute function follow_the_last_email();

-- As in `0026_restored_copies.sql`, with this table. Only the company of each row, and of any company.
grant select (company_id) on customer_emails to open_fatura_access;
do $$
begin
    execute format(
        'create policy counts_other_companies on customer_emails for select to %I using (true)',
        'open_fatura_access'
    );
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
        union all select 'customer_emails', company_id from customer_emails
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
