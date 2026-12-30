-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What the paper of a document says, kept when it's issued. A second copy has to have the same content (Despacho n.º
-- 8632/2014, 2.2.15), also after the program changes its words. The document has the hash of its sheet, which its own
-- hash protects.
--
-- The ones from before have none, and come out with the words of the program that prints them. They're all for training,
-- and `series_before_sheets` says which ones they are.
-- The hash of a sheet that isn't there can't be made now, or theirs would be another one.
alter table documents add column sheet_hash text check (sheet_hash ~ '^[0-9a-f]{64}$');
alter table receipts add column sheet_hash text check (sheet_hash ~ '^[0-9a-f]{64}$');

-- Apart from them, or issuing would also read the sheet of the document before. `text`, because `jsonb` changes the bytes.
create table document_sheets (
    company_id uuid not null,
    document_id uuid not null,
    sheet text not null,
    primary key (company_id, document_id),
    foreign key (company_id, document_id) references documents
);
-- A receipt and a document can have the same identifier.
create table receipt_sheets (
    company_id uuid not null,
    receipt_id uuid not null,
    sheet text not null,
    primary key (company_id, receipt_id),
    foreign key (company_id, receipt_id) references receipts
);

-- The last number of each series that was issued without a sheet. A series that isn't here never had one of those.
create table series_before_sheets (
    company_id uuid not null,
    series_id uuid not null,
    last_number bigint not null check (last_number > 0),
    primary key (company_id, series_id),
    foreign key (company_id, series_id) references series
);
do $$
declare
    ids uuid[];
    company uuid;
begin
    execute 'set local role open_fatura_access';
    select array_agg(id) into ids from companies;
    execute 'reset role';
    foreach company in array coalesce(ids, '{}') loop
        perform set_config('open_fatura.company_id', company::text, true);
        insert into series_before_sheets
            select company_id, id, last_number from series
            where company_id = current_company() and last_number > 0;
    end loop;
    perform set_config('open_fatura.company_id', '', true);
end $$;

create function sheet_hash_of(p_sheet text) returns text language sql immutable strict
    return encode(sha256(convert_to(p_sheet, 'UTF8')), 'hex');

-- The same rules as in the other tables of a company with what never changes.
do $$
declare
    name text;
begin
    foreach name in array array['document_sheets', 'receipt_sheets', 'series_before_sheets'] loop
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
        execute format('grant select on %I to open_fatura_app, open_fatura_checks', name);
        execute format('grant select (company_id) on %I to open_fatura_access', name);
        execute format(
            'create policy counts_other_companies on %I for select to %I using (true)',
            name, 'open_fatura_access'
        );
    end loop;
end $$;

-- Whatever is issued from now on has a sheet, so nothing else ever goes there.
create trigger never_added before insert on series_before_sheets
    for each statement execute function refuse_change();
create function is_from_before_sheets(p_series uuid, p_number bigint) returns boolean language sql stable
    return exists (
        select from series_before_sheets b
        where b.company_id = current_company() and b.series_id = p_series and p_number <= b.last_number
    );

-- Only the sheet that the document says that it has. So nobody adds one to a document from before, or changes the one
-- that it has for another.
create function refuse_other_sheet() returns trigger language plpgsql as $$
declare
    expected text;
begin
    if tg_table_name = 'document_sheets' then
        select sheet_hash into expected from documents
            where company_id = new.company_id and id = new.document_id;
    else
        select sheet_hash into expected from receipts
            where company_id = new.company_id and id = new.receipt_id;
    end if;
    if expected is distinct from sheet_hash_of(new.sheet) then
        raise exception 'the sheet isn''t the one of its document' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger is_its_sheet before insert on document_sheets
    for each row execute function refuse_other_sheet();
create trigger is_its_sheet before insert on receipt_sheets
    for each row execute function refuse_other_sheet();

-- Whether it's a recovered document, or has the number of one. The paper of these needs the number of the original
-- (Despacho n.º 8632/2014, 2.2.10 and 2.5.7), and nothing writes it yet. One for each kind, because a receipt and a
-- document can have the same identifier.
create function is_document_about_a_recovered_one(p_id uuid) returns boolean language sql stable
    return exists (
        select from documents d
        where d.company_id = current_company() and d.recovers_number is not null and (
            d.id = p_id
            or exists (
                select from documents o where o.company_id = current_company() and o.id = p_id
                    and o.replaces_document_id = d.id
            )
            or exists (
                select from document_lines l where l.company_id = current_company()
                    and l.document_id = p_id and l.corrects_document_id = d.id
            )
        )
    );
create function is_receipt_about_a_recovered_one(p_id uuid) returns boolean language sql stable
    return exists (
        select from documents d join receipt_lines l
            on l.company_id = current_company() and l.receipt_id = p_id and l.document_id = d.id
        where d.company_id = current_company() and d.recovers_number is not null
    );

-- At the end of the transaction, when it has its lines and its sheet. For any account, and however it's saved.
create function check_document_sheet() returns trigger language plpgsql as $$
begin
    if new.sheet_hash is null then
        if not (
            select s.training from series s
            where s.company_id = new.company_id and s.id = new.series_id
        ) or not (
            case tg_table_name
                when 'documents' then is_document_about_a_recovered_one(new.id)
                else is_receipt_about_a_recovered_one(new.id)
            end
        ) then
            raise exception 'a document needs its sheet' using errcode = 'restrict_violation';
        end if;
    elsif tg_table_name = 'documents' then
        if not exists (
            select from document_sheets s where s.company_id = new.company_id and s.document_id = new.id
        ) then
            raise exception 'a document needs its sheet' using errcode = 'restrict_violation';
        end if;
    elsif not exists (
        select from receipt_sheets s where s.company_id = new.company_id and s.receipt_id = new.id
    ) then
        raise exception 'a document needs its sheet' using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create constraint trigger has_its_sheet after insert on documents
    deferrable initially deferred for each row execute function check_document_sheet();
create constraint trigger has_its_sheet after insert on receipts
    deferrable initially deferred for each row execute function check_document_sheet();

-- The only way in which the application can issue one. Without the others, a program from before can't: it would leave a
-- document with no sheet, and a database that is newer than the program isn't refused.
create function issue_document_with_sheet(p_document jsonb, p_public_key bytea, p_sheet text) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform issue_document(p_document, p_public_key);
    insert into document_sheets
        select current_company(), (p_document ->> 'id')::uuid, p_sheet where p_sheet is not null;
end $$;
create function issue_receipt_with_sheet(p_receipt jsonb, p_public_key bytea, p_sheet text) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform issue_receipt(p_receipt, p_public_key);
    insert into receipt_sheets
        select current_company(), (p_receipt ->> 'id')::uuid, p_sheet where p_sheet is not null;
end $$;
revoke execute on function issue_document, issue_receipt from open_fatura_app;
revoke execute on function issue_document_with_sheet, issue_receipt_with_sheet from public;
grant execute on function issue_document_with_sheet, issue_receipt_with_sheet to open_fatura_app;

-- The same as before, with the tables of this migration.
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
        union all select 'restorations', company_id from restorations
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;

reset role;
revoke create on schema public from open_fatura_access;
