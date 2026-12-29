-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whose this database is. No name of a database says it, and there is no list that the companies share
-- (docs/duvidas-at.md, 4.4). The program asks each one when it starts, with the account of the checks.

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

create function company_here() returns table (id uuid, nif text)
    language sql stable security definer set search_path = public, pg_temp as $$
    select id, nif from companies order by id
$$;

-- What a screen shows about a session. It doesn't make the session last longer, as `use_session` does: whoever sees
-- the list of their companies isn't using all of them. No row if it ended. Without a role, the person left, or has to
-- change the password first.
create function about_session(p_session bytea, p_company uuid)
    returns table (login text, must_change boolean, company_name text, nif text, code text, role text)
    language sql stable security definer set search_path = public, pg_temp as $$
    select l.login, l.must_change, c.name, c.nif, m.code, m.role
    from live_session(p_session) l
        join companies c on c.id = p_company
        left join memberships m on m.user_id = l.user_id and m.company_id = c.id
            and m.removed_at is null and not l.must_change
$$;

-- Whether someone here already has this name, for whoever has an invitation. Someone who comes back has their old
-- account. `join_company` also says it, and counts it against the code.
create function is_name_taken(p_code bytea, p_login_hash bytea) returns boolean
    language sql stable security definer set search_path = public, pg_temp as $$
    select exists (select from access_codes
            where code_hash = p_code and user_id is null and used_at is null and ends_at > now())
        and exists (select from sign_ins where login_hash = p_login_hash)
$$;
revoke execute on function company_here, about_session, is_name_taken from public;
grant execute on function company_here to open_fatura_checks;
grant execute on function about_session, is_name_taken to open_fatura_app;

reset role;
revoke create on schema public from open_fatura_access;
