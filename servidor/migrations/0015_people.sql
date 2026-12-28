-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What the screens need to manage the people and the data of a company: to see who is there, to withdraw an
-- invitation, and to refuse a change made over an old version. The rest is in 0007_access.sql, with the order of
-- the locks. The law is Despacho n.º 8632/2014.

-- To talk about an invitation without its code, which can't be in an address, or anything made from it.
alter table access_codes add column id uuid not null unique default uuidv7();

-- Whoever changes one of these says which revision they had. With an old screen, someone could give back the role
-- of an administrator who had just lost it. The application can't write it.
alter table companies add column revision bigint not null default 1;
alter table memberships add column revision bigint not null default 1;

-- A new column counts too.
create function count_company_change() returns trigger language plpgsql as $$
begin
    new.revision := old.revision
        + case when to_jsonb(new) - 'revision' = to_jsonb(old) - 'revision' then 0 else 1 end;
    return new;
end $$;
create trigger counts_revisions before update on companies
    for each row execute function count_company_change();
create trigger counts_revisions before update on memberships
    for each row execute function count_company_change();

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- Everyone who works or worked in the company, and the invitations that nobody accepted. Only for its
-- administrators, and without the names to sign in with, which also work in other companies. An invitation that
-- ran out of time is also here, until `forget_old_access` deletes it.
create function company_people() returns table (
    is_invitation boolean, id uuid, user_code text, name text, role text, revision bigint,
    has_left boolean, can_sign_in boolean, ends_at timestamptz
) language plpgsql stable security definer set search_path = public, pg_temp as $$
begin
    if (current_session()).role <> 'admin' then
        raise exception 'only an administrator can do this'
            using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
    end if;
    -- In one query, or someone who joins in the meantime could be in neither list.
    return query select everyone.* from (
        select false as invites, m.user_id as person, m.code as code, m.name, m.role, m.revision,
            m.removed_at is not null,
            -- The same that `keep_an_admin` asks.
            m.removed_at is null and i.password_hash is not null,
            null::timestamptz
        from memberships m left join sign_ins i on i.user_id = m.user_id
        where m.company_id = current_company()
        union all
        select true, a.id, a.member_code, a.name, a.role, null, null, null, a.ends_at
        from access_codes a
        where a.company_id = current_company() and a.user_id is null and a.used_at is null
    ) everyone order by everyone.invites, lower(everyone.code), everyone.person;
end $$;

-- Until when a code works, for whoever just made it.
create function code_deadline(p_code bytea) returns timestamptz
    language sql stable security definer set search_path = public, pg_temp as $$
    select ends_at from access_codes where code_hash = p_code and used_at is null
$$;

-- As before, but it waits for whoever is coming in with the code that was lost. If not, that person would get the
-- user code, and nobody could use the new invitation.
create or replace function add_invitation(
    p_company uuid, p_created_by uuid, p_code bytea, p_member_code text, p_name text, p_role text
) returns void language plpgsql as $$
declare
    pending access_codes;
begin
    -- There is only one, because each one takes the place of the one before.
    select * into pending from access_codes
        where company_id = p_company and lower(member_code) = lower(p_member_code)
            and used_at is null
        for update;
    -- 3.3.6. The person would only find out after choosing a password.
    if exists (
        select from memberships
        where company_id = p_company and lower(code) = lower(p_member_code)
    ) then
        raise exception 'the code of the user is taken'
            using errcode = 'restrict_violation', constraint = 'memberships_code';
    end if;
    delete from access_codes
        where company_id = p_company and lower(member_code) = lower(p_member_code)
            and used_at is null;
    insert into access_codes (id, code_hash, company_id, created_by, member_code, name, role, ends_at)
        values (
            -- The same for the same person, so that whoever withdraws it from an old list ends the new code.
            case when (pending.name, pending.role) = (p_name, p_role) then pending.id else uuidv7() end,
            p_code, p_company, p_created_by, p_member_code, p_name, p_role,
            now() + interval '72 hours'
        );
end $$;

-- As before, but the invitation of someone else doesn't go away in silence.
create or replace function invite(p_code bytea, p_member_code text, p_name text, p_role text)
    returns void language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform current_admin();
    perform lock_who_asks(null);
    -- The same person again only needs another code, because the first one was lost.
    if exists (
        select from access_codes
        where company_id = current_company() and lower(member_code) = lower(p_member_code)
            and used_at is null and ends_at > now() and (name, role) <> (p_name, p_role)
    ) then
        raise exception 'someone else was invited with this code'
            using errcode = 'restrict_violation', constraint = 'access_not_invited_yet';
    end if;
    perform add_invitation(current_company(), (current_session()).person, p_code, p_member_code,
        p_name, p_role);
    perform log_admin('invited a person',
        jsonb_build_object('user_code', p_member_code, 'role', p_role));
end $$;

-- Asking twice is right, and so is asking for one that the administrator who made it took away when leaving.
-- But nobody can believe that it was withdrawn if someone came in with it.
create function withdraw_invitation(p_invitation uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    withdrawn access_codes;
begin
    perform current_admin();
    -- Waits for whoever is using it.
    delete from access_codes
        where company_id = current_company() and id = p_invitation and user_id is null
            and used_at is null
        returning * into withdrawn;
    if found then
        perform log_admin('withdrew an invitation',
            jsonb_build_object('user_code', withdrawn.member_code, 'role', withdrawn.role));
    elsif exists (
        select from access_codes
        where company_id = current_company() and id = p_invitation and user_id is null
    ) then
        raise exception 'someone already came in with the invitation'
            using errcode = 'restrict_violation', constraint = 'access_of_a_pending_invitation';
    end if;
end $$;

create function refuse_old_revision(p_read bigint, p_now bigint) returns void
    language plpgsql as $$
begin
    if p_read is distinct from p_now then
        raise exception 'someone else changed it in the meantime'
            using errcode = 'restrict_violation', constraint = 'access_of_the_last_revision';
    end if;
end $$;

-- Without these, the application could still change something without saying what it had read.
drop function change_member(uuid, text, text);
drop function remove_member(uuid);
drop function change_company(text, text, text, text, text);

-- Gives the new revision, or the one that it has if there is nothing to change: the answer of the first request
-- may have been lost.
create function change_member(p_user uuid, p_revision bigint, p_name text, p_role text) returns bigint
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    if p_role <> 'admin' then
        perform end_codes_from(p_user);
    end if;
    member := active_member(p_user);
    if (member.name, member.role) = (p_name, p_role) then
        return member.revision;
    end if;
    perform refuse_old_revision(p_revision, member.revision);
    -- Before the change, which may be to the administrator who is asking.
    perform log_admin('changed a person',
        jsonb_build_object('user_code', member.code, 'role', p_role));
    update memberships m set name = p_name, role = p_role
        where m.company_id = current_company() and m.user_id = p_user
        returning m.revision into member.revision;
    perform keep_an_admin();
    return member.revision;
end $$;

-- Someone who left can come back, and then the revision is another one. If the same request gets here again
-- after that, it doesn't take them out.
create function remove_member(p_user uuid, p_revision bigint) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    -- Asked again, because the first answer was lost.
    if exists (
        select from memberships
        where company_id = current_company() and user_id = p_user and removed_at is not null
    ) then
        return;
    end if;
    perform end_codes_from(p_user);
    -- The ones that this company offered them. They would still work outside of it.
    delete from access_codes
        where company_id = current_company() and user_id = p_user and used_at is null;
    member := active_member(p_user);
    perform refuse_old_revision(p_revision, member.revision);
    perform log_admin('removed a person', jsonb_build_object('user_code', member.code));
    update memberships set removed_at = now()
        where company_id = current_company() and user_id = p_user;
    perform keep_an_admin();
end $$;

-- The NIF isn't here, because it never changes. Documents that were already issued have their own copy.
create function change_company(
    p_revision bigint, p_name text, p_address text, p_city text, p_postal_code text, p_time_zone text
) returns bigint language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company companies;
begin
    perform current_admin();
    select * into company from companies where id = current_company();
    if (company.name, company.address, company.city, company.postal_code, company.time_zone)
        = (p_name, p_address, p_city, p_postal_code, p_time_zone)
    then
        return company.revision;
    end if;
    perform refuse_old_revision(p_revision, company.revision);
    update companies c set name = p_name, address = p_address, city = p_city,
        postal_code = p_postal_code, time_zone = p_time_zone
        where c.id = current_company()
        returning c.revision into company.revision;
    perform log_admin('changed the company', '{}');
    return company.revision;
end $$;

revoke execute on function
    company_people, code_deadline, withdraw_invitation, refuse_old_revision, change_member, remove_member,
    change_company
    from public;
grant execute on function
    company_people, code_deadline, withdraw_invitation, change_member, remove_member, change_company
    to open_fatura_app;

reset role;
revoke create on schema public from open_fatura_access;
