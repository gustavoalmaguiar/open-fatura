-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Drafts that screens and other programs save. They can still be incomplete. The law is Despacho n.º
-- 8632/2014, unless it says otherwise.

-- Postgres has numbers that aren't numbers, and issuing refuses them, so nobody can save them any
-- more. NaN comes after infinity. A draft that already has one stays as it is until someone saves it
-- again.
alter table draft_lines
    add constraint draft_amounts_are_numbers check (
        quantity > '-infinity' and quantity < 'infinity'
        and unit_price > '-infinity' and unit_price < 'infinity'
        and discount_percent > '-infinity' and discount_percent < 'infinity'
        and vat_percent > '-infinity' and vat_percent < 'infinity'
    ) not valid;

-- Whoever saves a draft says which revision they had, so that nobody writes over what someone else
-- saved in the meantime. The lines have no revision of their own: whoever changes them also updates
-- the draft, and before them.
alter table drafts
    add column revision bigint not null default 1,
    -- Lists are in this order, because it never changes while someone goes through the pages.
    add column created_at timestamptz check (isfinite(created_at)),
    -- Null in the drafts from before this migration, until someone saves them.
    add column changed_at timestamptz check (isfinite(changed_at)),
    -- The code of a person, or the name of a service, such as an integration. Null if nobody
    -- kept it, as in the drafts from before this migration.
    add column created_by text,
    add column created_by_kind text,
    add column changed_by text,
    add column changed_by_kind text,
    add constraint drafts_say_who_wrote_them check (
        num_nulls(created_by, created_by_kind) <> 1
        and num_nulls(changed_by, changed_by_kind) <> 1
        and created_by_kind in ('person', 'service')
        and changed_by_kind in ('person', 'service')
        and length(created_by) between 1 and 100
        and length(changed_by) between 1 and 100
    );
-- Most identifiers have the time in which they were made. Of the others, nothing says it. This
-- rewrites the table, so it also gets to the rows of every company.
alter table drafts alter column created_at type timestamptz using least(
    case when uuid_extract_version(id) = 7 then uuid_extract_timestamp(id) end, clock_timestamp()
);
alter table drafts
    alter column created_at set not null,
    alter column created_at set default clock_timestamp(),
    alter column changed_at set default clock_timestamp();
create index drafts_newest on drafts (company_id, created_at desc, id desc);

create function check_draft_change() returns trigger language plpgsql as $$
begin
    if (new.company_id, new.id, new.created_at, new.created_by, new.created_by_kind)
        is distinct from
        (old.company_id, old.id, old.created_at, old.created_by, old.created_by_kind)
    then
        raise exception 'where a draft came from never changes'
            using errcode = 'restrict_violation';
    end if;
    new.revision := old.revision + 1;
    new.changed_at := clock_timestamp();
    return new;
end $$;
create trigger counts_revisions before update on drafts
    for each row execute function check_draft_change();

-- Who writes a draft is whoever is signed in, and never what a request says. Services need credentials of
-- their own, and there are none yet. Without a session, only the owner of the tables writes them. This
-- runs with the privileges of the owner, so what counts is the account that connected.
create function note_author() returns trigger
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    if current_session_id() is null and session_user = 'open_fatura_owner' then
        return new;
    end if;
    new.changed_by := session_code();
    new.changed_by_kind := 'person';
    if tg_op = 'INSERT' then
        new.created_by := new.changed_by;
        new.created_by_kind := 'person';
    end if;
    return new;
end $$;
revoke execute on function note_author from public;
create trigger notes_author before insert or update on drafts
    for each row execute function note_author();

-- The drafts that are gone, issued or not, and who wrote and deleted them. A page or a program that still
-- has one can't bring it back. It has nothing else about them.
create table deleted_drafts (
    company_id uuid not null references companies,
    id uuid not null,
    created_by text,
    created_by_kind text,
    changed_by text,
    changed_by_kind text,
    -- If it was issued, who issued it. Null if it was in another way.
    deleted_by text,
    primary key (company_id, id)
);
alter table deleted_drafts enable row level security;
alter table deleted_drafts force row level security;
create policy same_company on deleted_drafts using (company_id = current_company());
create trigger never_changes before update or delete on deleted_drafts
    for each row execute function refuse_change();
create trigger never_emptied before truncate on deleted_drafts
    for each statement execute function refuse_change();
grant select on deleted_drafts to open_fatura_app;

-- With the privileges of the owner of the tables, because nobody else writes there.
create function keep_deleted_draft() returns trigger
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    insert into deleted_drafts values (old.company_id, old.id, old.created_by, old.created_by_kind,
        old.changed_by, old.changed_by_kind,
        case when current_session_id() is not null then session_code() end);
    return null;
end $$;
revoke execute on function keep_deleted_draft from public;
create trigger leaves_a_trace after delete on drafts
    for each row execute function keep_deleted_draft();

-- What happened to a draft that isn't there. An issued one was also deleted, so that comes first.
-- Whoever writes drafts may not be able to read documents, so it runs with the privileges of the
-- owner of the tables, who still only sees the current company. That one needs no session, so it asks for
-- it.
create function draft_fate(p_draft uuid) returns text
    security definer stable language plpgsql set search_path = public, pg_temp as $$
begin
    perform session_code();
    return case
        when exists (
            select from documents where company_id = current_company() and id = p_draft
        ) then 'issued'
        when exists (
            select from deleted_drafts where company_id = current_company() and id = p_draft
        ) then 'deleted'
    end;
end $$;
revoke execute on function draft_fate from public;
grant execute on function draft_fate to open_fatura_app;

-- The same as before, but also for the ones that were deleted, and for whoever can't read documents.
-- It still has to look after inserting, because the insert waits for whoever is issuing or deleting
-- the draft.
create or replace function refuse_issued_draft() returns trigger
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    if exists (select from documents where company_id = current_company() and id = new.id) then
        raise exception 'the draft was already issued'
            using errcode = 'restrict_violation', constraint = 'draft_not_issued';
    end if;
    if exists (select from deleted_drafts where company_id = current_company() and id = new.id) then
        raise exception 'the draft was deleted'
            using errcode = 'restrict_violation', constraint = 'draft_not_deleted';
    end if;
    return new;
end $$;
revoke execute on function refuse_issued_draft from public;

-- A draft as `SavedDraft` reads it in the application: what someone wrote, without what comes from
-- the other tables.
create function saved_draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'id', d.id,
            'revision', d.revision,
            'created_by', case when d.created_by is not null then
                jsonb_build_object('kind', d.created_by_kind, 'name', d.created_by) end,
            'changed_by', case when d.changed_by is not null then
                jsonb_build_object('kind', d.changed_by_kind, 'name', d.changed_by) end,
            'changed_at', epoch(d.changed_at),
            'content', jsonb_build_object(
                'series_id', d.series_id,
                'date', d.date,
                'customer', case
                    when d.customer_id is not null then jsonb_build_object('record', d.customer_id)
                    when d.final_consumer then to_jsonb('final_consumer'::text)
                    else to_jsonb('missing'::text)
                end,
                'corrects', case when d.corrects_document_id is not null then jsonb_build_object(
                    'invoice_id', d.corrects_document_id,
                    'reason', d.correction_reason,
                    'price_without_vat', d.price_without_vat
                ) end,
                'lines', (
                    select coalesce(jsonb_agg(
                        jsonb_build_object(
                            'product_id', l.product_id,
                            'description', l.description,
                            'quantity', l.quantity::text,
                            'unit_price', l.unit_price::text,
                            'discount_percent', l.discount_percent::text,
                            'tax_region', l.tax_region,
                            'vat_category', l.vat_category,
                            'vat_percent', l.vat_percent::text,
                            'exemption_code', l.exemption_code,
                            'tax_point_date', l.tax_point_date,
                            'corrects_line', l.corrects_line,
                            'units_returned', l.units_returned,
                            'corrects_vat', l.corrects_vat
                        )
                        order by l.line_number
                    ), '[]')
                    from draft_lines l
                    where l.company_id = current_company() and l.draft_id = d.id
                )
            )
        )
        from drafts d
        where d.company_id = current_company() and d.id = p_draft
    );

-- The same as before for customers and products with documents, but each refusal has the name of what
-- it keeps, so that whoever asked can see which field it is.
create or replace function check_customer_change() returns trigger language plpgsql as $$
declare
    had_nif boolean := coalesce(old.nif, '999999990') <> '999999990';
    has_nif boolean;
begin
    if not old.has_documents then
        return case tg_op when 'DELETE' then old else new end;
    end if;
    if tg_op = 'DELETE' then
        raise exception 'the customer has documents' using errcode = 'restrict_violation';
    end if;
    has_nif := coalesce(new.nif, '999999990') <> '999999990';
    if (new.company_id, new.id, new.code, new.has_documents)
        <> (old.company_id, old.id, old.code, old.has_documents)
    then
        raise exception 'the customer has documents'
            using errcode = 'restrict_violation', constraint = 'customer_keeps_code';
    end if;
    -- 3.3.3: the NIF can only be added.
    if had_nif and new.nif is distinct from old.nif then
        raise exception 'the NIF of a customer with documents never changes'
            using errcode = 'restrict_violation', constraint = 'customer_keeps_nif';
    end if;
    -- 3.3.4: without a NIF, the name can't change either.
    if not had_nif and not has_nif and new.name <> old.name then
        raise exception 'the name of a customer with documents and no NIF never changes'
            using errcode = 'restrict_violation', constraint = 'customer_keeps_name';
    end if;
    return new;
end $$;

create or replace function check_product_change() returns trigger language plpgsql as $$
begin
    if not old.has_documents then
        return case tg_op when 'DELETE' then old else new end;
    end if;
    if tg_op = 'DELETE' then
        raise exception 'the product has documents' using errcode = 'restrict_violation';
    end if;
    -- 3.3.5: the description can't change.
    if (new.company_id, new.id, new.code, new.description, new.has_documents)
        <> (old.company_id, old.id, old.code, old.description, old.has_documents)
    then
        raise exception 'the description of a product with documents never changes'
            using errcode = 'restrict_violation', constraint = case
                when new.code <> old.code then 'product_keeps_code'
                else 'product_keeps_description'
            end;
    end if;
    return new;
end $$;

-- The last code that each company gave to a customer or a product without one. It doesn't start from
-- the highest one that exists: that could be a NIF, or have no other after it.
create table given_codes (
    company_id uuid not null references companies,
    record text not null check (record in ('customer', 'product')),
    last bigint not null default 0,
    primary key (company_id, record)
);
alter table given_codes enable row level security;
alter table given_codes force row level security;
create policy same_company on given_codes using (company_id = current_company());
grant select, insert, update (last) on given_codes to open_fatura_app;

-- The next code that nobody has. Whoever asks for another one waits for this transaction. Someone can
-- still be writing the same one by hand, so saving it can fail.
create function next_code(p_record text) returns text language plpgsql as $$
declare
    given bigint;
begin
    insert into given_codes (company_id, record) values (current_company(), p_record)
        on conflict do nothing;
    select g.last into strict given from given_codes g
        where g.company_id = current_company() and g.record = p_record for update;
    loop
        given := given + 1;
        exit when not case p_record
            when 'customer' then exists (
                select from customers c
                where c.company_id = current_company() and c.code = given::text
            )
            else exists (
                select from products p
                where p.company_id = current_company() and p.code = given::text
            )
        end;
    end loop;
    update given_codes g set last = given
        where g.company_id = current_company() and g.record = p_record;
    return given;
end $$;

-- The same rules as in every other table with rows of a company (0008_people_issue.sql).
do $$
declare
    name text;
begin
    foreach name in array array['deleted_drafts', 'given_codes'] loop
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
    end loop;
end $$;

-- Lists of documents are in the order they were saved. The time has no fractions of a second, so the
-- ones of the same series follow their numbers. The identifiers come from the drafts, and say nothing.
create index documents_newest on documents
    (company_id, saved_at desc, series_id desc, number desc);
create index documents_of_customer on documents
    (company_id, customer_id, saved_at desc, series_id desc, number desc)
    where customer_id is not null;

-- Whether a customer is a taxable person for VAT, which an invoice has to identify (Código do IVA,
-- article 36(5)(a)). Null if nobody knows. It only changes the warnings.
alter table customers add column is_taxable_person boolean;
grant insert (is_taxable_person), update (is_taxable_person) on customers to open_fatura_app;
