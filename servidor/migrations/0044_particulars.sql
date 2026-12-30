-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What some companies and some trades have to say in what they write: the kind of company, where it's registered and its
-- capital (Código das Sociedades Comerciais, article 171), and the number of a licence or of a register. No document has it
-- yet. Everything is null in the companies from before, until an administrator answers.

-- What goes in the middle of a line of the paper.
create function is_one_line(p_text text, p_longest int) returns boolean language sql immutable strict
    return length(p_text) between 1 and p_longest and p_text !~ '[\x01-\x1f\x7f-\x9f]';

-- A list such as [{"activity": "producer", "of": "packaging", "number": "PT01000000"}]. The application says what is wrong
-- with one, and which activities there are.
create function are_registrations(p_list jsonb) returns boolean language sql immutable strict
    return case when jsonb_typeof(p_list) = 'array' and jsonb_array_length(p_list) <= 50 then (
        select count(*) = count(distinct it) and coalesce(bool_and(
            jsonb_typeof(it) = 'object'
            and it - array['activity', 'of', 'number'] = '{}'
            and jsonb_typeof(it -> 'activity') = 'string'
            and (it ->> 'of' is null or jsonb_typeof(it -> 'of') = 'string' and is_one_line(it ->> 'of', 100))
            and jsonb_typeof(it -> 'number') = 'string'
            and is_one_line(it ->> 'number', 20)
        ), true)
        from jsonb_array_elements(p_list) it
    ) else false end;

alter table companies
    -- Not only `kind`, which other tables have: a query with both would have to say which one.
    add column company_kind text check (company_kind in (
        'sole_trader', 'general_partnership', 'limited_by_quotas', 'limited_by_shares', 'limited_partnership',
        'partnership_by_shares', 'individual_establishment', 'cooperative', 'foreign_branch', 'other_entity'
    )),
    -- `CompanyID` in SAF-T has 50 characters, and the NIF and a space go there too (Portaria n.º 302/2016, annex I, 1.2).
    -- It can't have a ^ either.
    add column registry text check (is_one_line(registry, 40) and strpos(registry, '^') = 0),
    add column capital numeric(15, 2) check (capital > 0),
    -- Null if all of it is.
    add column paid_in numeric(15, 2) check (paid_in >= 0),
    -- Whether the equity of the last balance is half of the capital or less, and then how much it is. It can be below zero.
    -- Null while nobody knows. The answer is of a day, because the next balance has another one.
    add column has_low_equity boolean,
    add column equity numeric(15, 2),
    add column equity_told_on date,
    add column in_liquidation boolean not null default false,
    -- Of a branch: what the company is in its country, such as `S.L.`, its head office, where it's registered and its
    -- number there. The address of the branch is the one of the company here.
    add column origin_kind text check (is_one_line(origin_kind, 40)),
    add column origin_seat text check (is_one_line(origin_seat, 200)),
    add column origin_registry text check (is_one_line(origin_registry, 40)),
    add column origin_number text check (is_one_line(origin_number, 30)),
    -- Null while nobody answers. An empty list says that there are none.
    add column registrations jsonb check (are_registrations(registrations)),
    add constraint companies_have_what_their_kind_has check (
        -- Someone who works in their own name can also be in the register, and then SAF-T says where (Portaria n.º 302/2016,
        -- annex I, 1.2).
        (registry is null or company_kind is not null)
        and (num_nonnulls(capital, paid_in) = 0 or coalesce(company_kind in (
            'limited_by_quotas', 'limited_by_shares', 'partnership_by_shares', 'cooperative'
        ), false))
        and (has_low_equity is null or coalesce(company_kind in (
            'limited_by_quotas', 'limited_by_shares', 'partnership_by_shares'
        ), false))
        and (not in_liquidation or coalesce(company_kind not in ('sole_trader', 'other_entity'), false))
        and case num_nonnulls(origin_kind, origin_seat, origin_registry, origin_number)
            when 0 then true
            when 4 then coalesce(company_kind = 'foreign_branch', false)
            else false
        end
    ),
    add constraint companies_have_their_capital check (
        (paid_in is null or coalesce(paid_in < capital, false))
        and (equity is not null) = coalesce(has_low_equity, false)
        and (equity is null or coalesce(equity * 2 <= capital, false))
        and (equity_told_on is null) = (has_low_equity is null)
    );
grant update (
    company_kind, registry, capital, paid_in, has_low_equity, equity, equity_told_on, in_liquidation, origin_kind, origin_seat,
    origin_registry, origin_number, registrations
) on companies to open_fatura_access;

-- Almost every company approves the accounts of a year by the end of March (Código das Sociedades Comerciais, article
-- 65(5)), so from 1 April an answer from before is of another balance.
create function is_equity_due(p_told_on date, p_today date) returns boolean language sql immutable
    return p_told_on < make_date(
        extract(year from p_today)::int - case when extract(month from p_today) < 4 then 1 else 0 end, 4, 1
    );

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- By itself, and not in `change_company`: a screen that doesn't show it can't erase it. The revision is the one of the
-- company. Gives the new one, or the one that it has if there is nothing to change. Whoever keeps an old answer about the
-- equity says so, or changing something else would make it look new. That answer is about half of the capital, so it has to
-- be given again when the capital changes.
create function change_particulars(p_revision bigint, p_new jsonb, p_confirms_equity boolean) returns bigint
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    before companies;
    after companies;
    today date;
begin
    perform current_admin();
    select * into before from companies where id = current_company();
    today := (now() at time zone before.time_zone)::date;
    after := before;
    after.company_kind := p_new ->> 'kind';
    after.registry := p_new ->> 'registry';
    after.capital := (p_new ->> 'capital')::numeric;
    after.paid_in := (p_new ->> 'paid_in')::numeric;
    after.has_low_equity := (p_new ->> 'has_low_equity')::boolean;
    after.equity := (p_new ->> 'equity')::numeric;
    after.in_liquidation := (p_new ->> 'in_liquidation')::boolean;
    after.origin_kind := p_new ->> 'origin_kind';
    after.origin_seat := p_new ->> 'origin_seat';
    after.origin_registry := p_new ->> 'origin_registry';
    after.origin_number := p_new ->> 'origin_number';
    after.registrations := nullif(p_new -> 'registrations', 'null');
    if after.has_low_equity is null then
        after.equity_told_on := null;
    elsif (after.has_low_equity, after.equity) is distinct from (before.has_low_equity, before.equity)
        or p_confirms_equity
            and (after.capital is distinct from before.capital or is_equity_due(before.equity_told_on, today))
    then
        after.equity_told_on := today;
    elsif after.capital is distinct from before.capital then
        -- With an old screen, it can be the other person who changed it.
        perform refuse_old_revision(p_revision, before.revision);
        raise exception 'the capital changed, and the answer about the equity is from before'
            using errcode = 'restrict_violation', constraint = 'equity_of_this_capital';
    end if;
    if after is not distinct from before then
        return before.revision;
    end if;
    perform refuse_old_revision(p_revision, before.revision);
    update companies c set
        company_kind = after.company_kind, registry = after.registry, capital = after.capital, paid_in = after.paid_in,
        has_low_equity = after.has_low_equity, equity = after.equity, equity_told_on = after.equity_told_on,
        in_liquidation = after.in_liquidation, origin_kind = after.origin_kind, origin_seat = after.origin_seat,
        origin_registry = after.origin_registry, origin_number = after.origin_number,
        registrations = after.registrations
        where c.id = current_company()
        returning c.revision into after.revision;
    perform log_admin('changed the particulars of the company', '{}');
    return after.revision;
end $$;

-- As in `0026_restored_copies.sql`, with the kind of company. Whoever creates one always knows it, and its administrators
-- answer the rest. A program from before doesn't say it.
drop function create_company(text, text, text, text, text, text, bytea, text, text);
create function create_company(
    p_nif text, p_company_name text, p_address text, p_city text, p_postal_code text,
    p_time_zone text, p_code bytea, p_member_code text, p_name text, p_kind text default null
) returns uuid language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := uuidv7();
begin
    insert into companies (id, nif, name, address, city, postal_code, time_zone, company_kind) values (
        company, p_nif, p_company_name, p_address, p_city, p_postal_code, p_time_zone, p_kind
    );
    perform log_access(company, null, 'created the company', '{}');
    perform invite_administrator(company, p_code, p_member_code, p_name);
    perform know_this_database();
    return company;
end $$;

revoke execute on function change_particulars, create_company from public;
grant execute on function change_particulars to open_fatura_app;
grant execute on function create_company to open_fatura_owner;

reset role;
revoke create on schema public from open_fatura_access;
