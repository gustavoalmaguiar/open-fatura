-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Who can sign in, and what they can do with the people of a company. The law is Despacho n.º
-- 8632/2014, unless it says otherwise.
--
-- `open_fatura_access` owns every function here. It's the only account that sees the people of all
-- the companies, and nobody can connect with it. The functions only answer to whoever shows a
-- session, a password or a code, so the application can't take the place of someone, even if it
-- gets the company wrong.

do $$
declare
    access oid := (select oid from pg_roles where rolname = 'open_fatura_access');
begin
    if access is null or not pg_has_role(current_user, access, 'set')
        -- With this one the owner of the tables would see every company.
        or pg_has_role(current_user, access, 'usage')
        -- Whoever connected with it would see everything here.
        or (select rolcanlogin from pg_roles where oid = access)
        or not exists (select from pg_roles where rolname = 'open_fatura_checks')
    then
        raise exception 'an administrator has to run servidor/setup.sql again before this migration';
    end if;
    -- Directly. Whoever can only give it to others doesn't see what it sees.
    if exists (
        select from pg_auth_members
        where roleid = access and member <> current_user::regrole and (inherit_option or set_option)
    ) then
        raise exception 'only open_fatura_owner can belong to open_fatura_access';
    end if;
    if exists (
        select from pg_roles
        where rolname in ('open_fatura_access', 'open_fatura_checks') and (rolsuper or rolbypassrls)
    ) then
        raise exception 'the accounts can''t be superusers or have BYPASSRLS';
    end if;
end $$;

-- How each person signs in. The database never sees the password, only what Argon2id makes of it.
create table sign_ins (
    user_id uuid primary key references users,
    -- In lower case and without accents, so that there is only one way to write each one.
    login text not null unique check (login ~ '^[a-z0-9._@+-]{3,100}$'),
    -- What the application asks with. See `login_hash`.
    login_hash bytea not null unique check (length(login_hash) = 32),
    -- Whoever signs in needs these to get to the same result. OWASP, Password Storage Cheat Sheet:
    -- at least 19 MiB, 2 passes and 1 lane.
    salt bytea not null check (length(salt) = 16),
    memory_kib integer not null check (memory_kib >= 19456),
    passes integer not null check (passes >= 2),
    lanes integer not null check (lanes >= 1),
    -- SHA-256 of the result, so that whoever reads a copy of the database can't sign in with it.
    -- Null if it was taken away: no password is right until the person uses a code.
    password_hash bytea check (length(password_hash) = 32),
    -- Until the person chooses another password, there is nothing else to do (3.1.1).
    must_change boolean not null default false
);

-- By name and not by address, whether the name exists or not.
create table failed_sign_ins (
    login_hash bytea primary key check (length(login_hash) = 32),
    failures integer not null default 0,
    last_at timestamptz not null default clock_timestamp(),
    blocked_until timestamptz
);

create table sessions (
    -- What goes in the log. It opens nothing.
    id uuid primary key default uuidv7(),
    -- SHA-256 of what the browser keeps.
    token_hash bytea not null unique check (length(token_hash) = 32),
    user_id uuid not null references users,
    started_at timestamptz not null default now(),
    -- Each use moves the end, up to the limit. An installation can only make them shorter.
    idle interval not null check (idle between '1 minute' and '60 minutes'),
    ends_at timestamptz not null,
    limit_at timestamptz not null,
    ended_at timestamptz,
    check (limit_at between started_at + interval '1 minute' and started_at + interval '12 hours'),
    check (ends_at <= limit_at)
);
create index sessions_of_user on sessions (user_id);

-- What someone gets in hand to come in for the first time, or after forgetting the password. It's
-- used once, and only to choose a password (docs/duvidas-at.md, 5.8).
create table access_codes (
    -- SHA-256 of the code.
    code_hash bytea primary key check (length(code_hash) = 32),
    -- Null if it came from whoever runs the installation, for someone who may be in several.
    company_id uuid references companies,
    -- The administrator who asked for it. Null if it was whoever runs the installation.
    created_by uuid references users,
    -- Who can choose another password with it. Null in an invitation.
    user_id uuid references users,
    -- What an invited person will have in `memberships`.
    member_code text check (member_code ~ '^[A-Za-z0-9._@-]{1,30}$'),
    name text check (name ~ '[^[:space:]]'),
    role text check (role in ('admin', 'member')),
    created_at timestamptz not null default now(),
    ends_at timestamptz not null,
    used_at timestamptz,
    -- Names that someone tried to take with it, and that already exist.
    taken_names integer not null default 0,
    constraint invites_or_recovers check (
        case when user_id is null
            then company_id is not null and num_nulls(member_code, name, role) = 0
            else num_nonnulls(member_code, name, role) = 0
        end
    )
);
create index access_codes_of_company on access_codes (company_id);
create index access_codes_of_user on access_codes (user_id);

-- How many names that already exist were tried in each company, with any invitation, since a moment that
-- is at most a day ago. An administrator can make as many invitations as they want.
create table taken_names (
    company_id uuid primary key references companies,
    since timestamptz not null default now(),
    names integer not null default 0
);

-- Makes up a salt for each name that doesn't exist, always the same one. 244 random bits.
create table made_up_salts (
    only_one boolean primary key default true check (only_one),
    secret text not null default gen_random_uuid()::text || gen_random_uuid()::text
);

do $$
declare
    name text;
begin
    foreach name in array array[
        'sign_ins', 'failed_sign_ins', 'sessions', 'access_codes', 'taken_names',
        'made_up_salts'
    ] loop
        execute format('alter table %I enable row level security', name);
        execute format('alter table %I force row level security', name);
        execute format(
            'create policy only_access on %I to open_fatura_access using (true)', name
        );
        execute format('grant select, insert, update, delete on %I to open_fatura_access', name);
    end loop;
end $$;

create policy across_companies on companies to open_fatura_access using (true);
create policy across_companies on users to open_fatura_access using (true);
create policy across_companies on memberships to open_fatura_access using (true);
create policy across_companies on audit_log for insert to open_fatura_access with check (true);
grant select, insert, update (name, address, city, postal_code, time_zone)
    on companies to open_fatura_access;
grant insert on users to open_fatura_access;
grant select, insert, update (name, role, removed_at) on memberships to open_fatura_access;
grant insert (company_id, user_code, action, details) on audit_log to open_fatura_access;

-- Nobody could sign in until now, so there are no names to correct.
alter table memberships
    add constraint memberships_have_a_name check (name ~ '[^[:space:]]');

-- All that the application writes in `audit_log` by itself. The rest comes from functions, which know who
-- is asking. If not, the log could say that someone did what they didn't.
do $$
begin
    execute format(
        'create policy only_functions_log_the_rest on audit_log as restrictive for insert
         with check (current_user in (%L, ''open_fatura_access'') or action in (
             ''confirmed a date in the future'', ''confirmed a clock that is behind'',
             ''confirmed that the price had no VAT'', ''exported SAF-T'', ''printed the original''
         ))', current_user
    );
end $$;

-- From now on the application goes through the functions below, which see who is asking.
revoke insert, update on companies, users, memberships from open_fatura_app;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

insert into made_up_salts default values;

---------------------------------------------------------------------------------------------------
-- What the other functions use. Nobody else can call these.
--
-- Whoever locks more than one of these does it in this order, or two of them could wait for each other:
-- the company, the failed attempts, the person in `sign_ins`, the codes in the order of `lock_codes`,
-- the person in `memberships`, and the sessions.

-- A session that didn't end. `must_change` is for whoever calls this to look at.
create function live_session(p_session bytea)
    returns table (id uuid, user_id uuid, login text, must_change boolean) language sql stable as $$
    select s.id, s.user_id, i.login, i.must_change
    from sessions s join sign_ins i on i.user_id = s.user_id
    where s.token_hash = p_session and s.ended_at is null and s.ends_at > now()
$$;

-- The same, for whoever can do something with it. Each problem has a name of its own, because each one
-- has another way out.
create function working_session(p_session bytea) returns table (id uuid, user_id uuid)
    language plpgsql stable as $$
declare
    live record;
begin
    select * into live from live_session(p_session);
    if not found then
        raise exception 'the session ended'
            using errcode = 'insufficient_privilege', constraint = 'needs_a_session';
    end if;
    if live.must_change then
        raise exception 'the person has to change the password first'
            using errcode = 'insufficient_privilege', constraint = 'needs_a_new_password';
    end if;
    return query select live.id, live.user_id;
end $$;

create function add_session(p_user uuid, p_session bytea, p_limit interval, p_idle interval)
    returns void language sql as $$
    insert into sessions (token_hash, user_id, idle, limit_at, ends_at) values (
        p_session, p_user, p_idle, now() + p_limit, now() + least(p_limit, p_idle)
    )
$$;

-- People sometimes write the password in the place of the name, and the parameters can end up in the log
-- of Postgres. So, until someone joins, a name only gets here like this.
create function login_hash(p_login text) returns bytea language sql immutable
    return sha256(convert_to(lower(p_login), 'UTF8'));

-- Compares the password of a name. A wrong one has to be counted, so this never raises an error for
-- it: whoever calls has to commit.
--
-- The fifth failure in a row blocks the name for a minute, and each one after that for twice as long,
-- up to 15. It's never for good, or anyone could lock someone else out. The row stays locked, so
-- attempts made at the same time all count.
create function check_password(
    p_login_hash bytea, p_result bytea, out outcome text, out wait_seconds integer, out person uuid
) language plpgsql as $$
declare
    attempt failed_sign_ins;
    moment timestamptz;
begin
    insert into failed_sign_ins as f (login_hash) values (p_login_hash)
        on conflict (login_hash) do update set login_hash = excluded.login_hash
        returning f.* into attempt;
    -- Only after the lock.
    moment := clock_timestamp();
    if attempt.blocked_until > moment then
        outcome := 'blocked';
        wait_seconds := ceil(extract(epoch from attempt.blocked_until - moment));
        return;
    end if;
    -- With a lock, so that nobody comes in with a password that is being changed.
    select i.user_id into person from sign_ins i
        where i.login_hash = p_login_hash and i.password_hash = sha256(p_result) for update;
    if found then
        delete from failed_sign_ins f where f.login_hash = attempt.login_hash;
        outcome := 'ok';
        return;
    end if;
    if attempt.last_at < moment - interval '1 day' then
        attempt.failures := 0;
    end if;
    attempt.failures := attempt.failures + 1;
    update failed_sign_ins f set failures = attempt.failures, last_at = moment,
        blocked_until = case when attempt.failures >= 5 then
            moment + least(15, power(2, least(attempt.failures - 5, 4))) * interval '1 minute'
        end
        where f.login_hash = attempt.login_hash;
    outcome := 'wrong';
end $$;

-- Every code that isn't used yet for this person or from this person, and another one.
create function lock_codes(p_user uuid, p_code bytea) returns void language plpgsql as $$
begin
    perform from access_codes
        where code_hash = p_code or (used_at is null and p_user in (user_id, created_by))
        order by code_hash for update;
end $$;

-- Ends the codes that this person made. Someone else may have asked for them, with the old password.
create function drop_codes_from(p_user uuid) returns void language sql as $$
    select lock_codes(p_user, null);
    delete from access_codes where used_at is null and created_by = p_user;
$$;

create function end_sessions(p_user uuid) returns void language sql as $$
    update sessions set ended_at = now()
        where user_id = p_user and ended_at is null and ends_at > now();
$$;

-- Ends everything that was opened with a password that isn't good any more.
create function end_access(p_user uuid) returns void language sql as $$
    select drop_codes_from(p_user);
    delete from access_codes where used_at is null and user_id = p_user;
    select end_sessions(p_user);
$$;

-- The old password only works to choose another one. A code that someone else made for this person stays,
-- because it's another way to do the same.
create function demand_new_password(p_user uuid) returns void language sql as $$
    update sign_ins set must_change = true where user_id = p_user;
    select drop_codes_from(p_user);
    select end_sessions(p_user);
$$;

create function set_password(
    p_user uuid, p_salt bytea, p_memory_kib integer, p_passes integer, p_lanes integer,
    p_result bytea
) returns void language sql as $$
    update sign_ins set salt = p_salt, memory_kib = p_memory_kib, passes = p_passes,
        lanes = p_lanes, password_hash = sha256(p_result), must_change = false
        where user_id = p_user;
    select end_access(p_user);
$$;

-- A code that shouldn't work any more is deleted. An earlier end isn't enough, because whoever is using
-- it can have started before.
--
-- Uses a code. If the rest fails, the code can still be used, because it's the same transaction.
create function take_code(p_code bytea, p_invites boolean) returns access_codes
    language plpgsql as $$
declare
    taken access_codes;
begin
    update access_codes set used_at = now()
        where code_hash = p_code and (user_id is null) = p_invites
            and used_at is null and ends_at > now()
        returning * into taken;
    if not found then
        raise exception 'the code doesn''t work any more'
            using errcode = 'restrict_violation', constraint = 'access_code_works';
    end if;
    return taken;
end $$;

-- `audit_log` never goes away, so it has the codes of the users and not their names.
create function log_access(p_company uuid, p_user_code text, p_action text, p_details jsonb)
    returns void language sql as $$
    insert into audit_log (company_id, user_code, action, details)
        values (p_company, p_user_code, p_action, p_details)
$$;

-- The same for something that happens to a person, in every company where they work.
create function log_person(p_user uuid, p_action text) returns void language sql as $$
    select log_access(company_id, null, p_action, jsonb_build_object('user_code', code))
        from memberships where user_id = p_user and removed_at is null
$$;

---------------------------------------------------------------------------------------------------
-- Before choosing a company.

-- What is needed to work out the result for a password. A name that doesn't exist also gets an
-- answer, always the same, or this would tell which ones do.
create function sign_in_parameters(
    p_login_hash bytea, out salt bytea, out memory_kib integer, out passes integer, out lanes integer
) language plpgsql stable security definer set search_path = public, pg_temp as $$
begin
    select i.salt, i.memory_kib, i.passes, i.lanes into salt, memory_kib, passes, lanes
        from sign_ins i where i.login_hash = p_login_hash;
    if not found then
        -- The same as `Cost::CURRENT` in the application.
        select substring(sha256(convert_to(m.secret, 'UTF8') || p_login_hash) for 16), 19456, 2, 1
            into salt, memory_kib, passes, lanes from made_up_salts m;
    end if;
end $$;

-- Signs in with the result of Argon2id. `outcome` is `ok`, `wrong` or `blocked`.
create function sign_in(
    p_login_hash bytea, p_result bytea, p_session bytea, p_limit interval, p_idle interval,
    out outcome text, out wait_seconds integer
) language plpgsql security definer set search_path = public, pg_temp as $$
declare
    checked record;
begin
    select * into checked from check_password(p_login_hash, p_result);
    outcome := checked.outcome;
    wait_seconds := checked.wait_seconds;
    if outcome = 'ok' then
        perform add_session(checked.person, p_session, p_limit, p_idle);
    end if;
end $$;

-- Who has this session, which goes on for some more time. No row if it ended.
create function use_session(p_session bytea)
    returns table (login text, must_change boolean, ends_at timestamptz)
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    update sessions s set ends_at = least(s.limit_at, now() + s.idle)
        where s.token_hash = p_session and s.ended_at is null and s.ends_at > now()
            -- Not in every request.
            and least(s.limit_at, now() + s.idle) > s.ends_at + interval '30 seconds';
    return query select l.login, l.must_change, s.ends_at
        from live_session(p_session) l join sessions s on s.id = l.id;
end $$;

create function end_session(p_session bytea) returns void
    language sql security definer set search_path = public, pg_temp as $$
    update sessions set ended_at = now() where token_hash = p_session and ended_at is null
$$;

-- Whoever has the session still has to know the old password. Ends every session, and starts another.
create function change_password(
    p_session bytea, p_old bytea, p_salt bytea, p_memory_kib integer, p_passes integer,
    p_lanes integer, p_result bytea, p_new_session bytea,
    out outcome text, out wait_seconds integer
) language plpgsql security definer set search_path = public, pg_temp as $$
declare
    live record;
    checked record;
begin
    select l.login, s.limit_at - s.started_at as lasts, s.idle into live
        from live_session(p_session) l join sessions s on s.id = l.id;
    if not found then
        raise exception 'the session ended'
            using errcode = 'insufficient_privilege', constraint = 'needs_a_session';
    end if;
    select * into checked from check_password(login_hash(live.login), p_old);
    outcome := checked.outcome;
    wait_seconds := checked.wait_seconds;
    if outcome = 'ok' then
        -- Again, because the session may have ended while it waited.
        perform from live_session(p_session);
        if not found then
            raise exception 'the session ended'
                using errcode = 'insufficient_privilege', constraint = 'needs_a_session';
        end if;
        perform set_password(checked.person, p_salt, p_memory_kib, p_passes, p_lanes, p_result);
        perform add_session(checked.person, p_new_session, live.lasts, live.idle);
    end if;
end $$;

-- The companies of whoever has this session.
create function my_companies(p_session bytea)
    returns table (company_id uuid, name text, code text, role text)
    language sql stable security definer set search_path = public, pg_temp as $$
    select c.id, c.name, m.code, m.role
    from live_session(p_session) l
        join memberships m on m.user_id = l.user_id
        join companies c on c.id = m.company_id
    where not l.must_change and m.removed_at is null
    order by c.name, c.id
$$;

-- What a code is for, so that the screen knows what to ask. No row if it doesn't work any more.
create function about_code(p_code bytea)
    returns table (invites boolean, company text, name text, login text)
    language sql stable security definer set search_path = public, pg_temp as $$
    select a.user_id is null, case when a.user_id is null then c.name end, a.name, i.login
    from access_codes a
        left join companies c on c.id = a.company_id
        left join sign_ins i on i.user_id = a.user_id
    where a.code_hash = p_code and a.used_at is null and a.ends_at > now()
$$;

-- Someone new, who chooses how to sign in. Whoever sent the invitation never does it, or they could
-- take the name of someone else and wait for another company to invite it.
--
-- `outcome` is `ok`, `taken` or `too many`. A name that exists isn't an error, because it has to be
-- counted, or invitations would tell who signs in. A code stops working at the fifth one, and a company
-- has 20 in a day.
create function join_company(
    p_code bytea, p_login text, p_salt bytea, p_memory_kib integer, p_passes integer,
    p_lanes integer, p_result bytea, out outcome text, out wait_seconds integer
) language plpgsql security definer set search_path = public, pg_temp as $$
declare
    invitation access_codes := take_code(p_code, true);
    person uuid := uuidv7();
    tried integer;
begin
    -- Whoever joins the same company waits here.
    insert into taken_names as t (company_id) values (invitation.company_id)
        on conflict (company_id) do update set
            since = case when t.since < now() - interval '1 day' then now() else t.since end,
            names = case when t.since < now() - interval '1 day' then 0 else t.names end
        returning t.names, ceil(extract(epoch from t.since + interval '1 day' - now()))
        into tried, wait_seconds;
    -- Before looking, so that it says the same for every name.
    if tried >= 20 then
        update access_codes set used_at = null where code_hash = p_code;
        outcome := 'too many';
        return;
    end if;
    wait_seconds := null;
    if exists (select from sign_ins where login = lower(p_login)) then
        update taken_names set names = names + 1 where company_id = invitation.company_id;
        outcome := 'taken';
        if invitation.taken_names >= 4 then
            delete from access_codes where code_hash = p_code;
        else
            update access_codes set used_at = null, taken_names = taken_names + 1
                where code_hash = p_code;
        end if;
        return;
    end if;
    outcome := 'ok';
    insert into users (id) values (person);
    insert into sign_ins
            (user_id, login, login_hash, salt, memory_kib, passes, lanes, password_hash)
        values (person, lower(p_login), login_hash(p_login), p_salt, p_memory_kib, p_passes, p_lanes,
            sha256(p_result));
    insert into memberships (company_id, user_id, code, name, role) values (
        invitation.company_id, person, invitation.member_code, invitation.name, invitation.role
    );
    perform log_access(invitation.company_id, invitation.member_code, 'joined the company',
        jsonb_build_object('role', invitation.role));
end $$;

-- Someone who already signs in. Whoever comes back to a company keeps the code they had, because it
-- never changes (3.3.6). Gives the name to sign in with, as the other two do.
create function accept_invite(p_session bytea, p_code bytea) returns text
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    invitation access_codes;
    live record;
    before memberships;
begin
    select * into live from working_session(p_session);
    -- `person_only_here` waits for this one.
    perform from sign_ins where user_id = live.user_id for update;
    perform lock_codes(live.user_id, p_code);
    invitation := take_code(p_code, true);
    -- The administrator of the first company could still use one to get into this one.
    delete from access_codes
        where user_id = live.user_id and used_at is null;
    select * into before from memberships
        where company_id = invitation.company_id and user_id = live.user_id for update;
    -- Again, because the session may have ended while it waited, or the password may have to change.
    perform working_session(p_session);
    if before.user_id is null then
        insert into memberships (company_id, user_id, code, name, role) values (
            invitation.company_id, live.user_id, invitation.member_code, invitation.name,
            invitation.role
        ) returning * into before;
    elsif before.removed_at is null then
        raise exception 'the person is already in the company'
            using errcode = 'restrict_violation', constraint = 'access_not_a_member_yet';
    else
        update memberships set name = invitation.name, role = invitation.role, removed_at = null
            where company_id = invitation.company_id and user_id = live.user_id;
    end if;
    perform log_access(invitation.company_id, before.code, 'joined the company',
        jsonb_build_object('role', invitation.role));
    return (select login from sign_ins where user_id = live.user_id);
end $$;

-- Chooses another password with a code. Gives the name to sign in with, which may also be forgotten.
create function recover_access(
    p_code bytea, p_salt bytea, p_memory_kib integer, p_passes integer, p_lanes integer,
    p_result bytea
) returns text language plpgsql security definer set search_path = public, pg_temp as $$
declare
    person uuid;
    name text;
begin
    select i.user_id, i.login into person, name
        from access_codes a join sign_ins i on i.user_id = a.user_id where a.code_hash = p_code;
    -- In the order of `check_password`, or one could wait for the other.
    delete from failed_sign_ins f where f.login_hash = login_hash(name);
    perform from sign_ins where user_id = person for update;
    perform lock_codes(person, p_code);
    -- Only now, because the code may have ended while it waited.
    perform take_code(p_code, false);
    perform set_password(person, p_salt, p_memory_kib, p_passes, p_lanes, p_result);
    perform log_person(person, 'recovered the access');
    return name;
end $$;

-- How long these stay is our choice, because we found no period in the law (docs/duvidas-at.md, 5.11).
-- What gives and takes permissions is in `audit_log`, which stays.
create function forget_old_access() returns void
    language sql security definer set search_path = public, pg_temp as $$
    delete from failed_sign_ins where last_at < now() - interval '1 day';
    delete from taken_names where since < now() - interval '1 day';
    delete from sessions where coalesce(ended_at, ends_at) < now() - interval '90 days';
    delete from access_codes where coalesce(used_at, ends_at) < now() - interval '90 days';
$$;

---------------------------------------------------------------------------------------------------
-- In the company of the current transaction, for whoever has its session.

-- Whoever is asking. `open_fatura.session` has the SHA-256 of the session, in hexadecimal.
--
-- Without a session it's always an error, and never an empty answer. In read committed, a session can
-- end between two statements, and then the documents of the company would seem to have gone away.
create function current_session(out id uuid, out person uuid, out code text, out role text)
    language plpgsql stable security definer set search_path = public, pg_temp as $$
begin
    select l.id, l.user_id into id, person
        from working_session(
            decode(nullif(current_setting('open_fatura.session', true), ''), 'hex')
        ) l;
    select m.code, m.role into code, role from memberships m
        where m.company_id = current_company() and m.user_id = person and m.removed_at is null;
    -- The same for a company that doesn't exist.
    if not found then
        raise exception 'the person doesn''t work in this company'
            using errcode = 'insufficient_privilege', constraint = 'needs_a_membership';
    end if;
end $$;

-- Refuses whoever isn't an administrator of the company. The company stays locked, or two administrators could
-- remove each other at the same time.
create function current_admin() returns void language plpgsql as $$
begin
    perform current_session();
    perform from companies where id = current_company() for no key update;
    -- Again, because someone may have removed them in the meantime.
    if (current_session()).role <> 'admin' then
        raise exception 'only an administrator can do this'
            using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
    end if;
end $$;

-- Writes in the log who is asking, and confirms the session again. Whoever calls this first waits for
-- every row it needs, because the session may end in the meantime.
create function log_admin(p_action text, p_details jsonb) returns void language sql as $$
    select log_access(current_company(), s.code, p_action, p_details) from current_session() s
$$;

-- Locks whoever is asking, and someone else if there is one, before making a code. Whoever ends the
-- access of the first waits, and then finds the code. In order, because two administrators can make a
-- code for each other at the same time.
create function lock_who_asks(p_user uuid) returns void language plpgsql as $$
begin
    perform from sign_ins where user_id in ((current_session()).person, p_user)
        order by user_id for update;
    -- Again, because their access may have ended in the meantime.
    perform current_session();
end $$;

create function active_member(p_user uuid) returns memberships language plpgsql as $$
declare
    member memberships;
begin
    select * into member from memberships
        where company_id = current_company() and user_id = p_user and removed_at is null for update;
    if not found then
        raise exception 'the person isn''t in the company'
            using errcode = 'restrict_violation', constraint = 'access_of_a_member';
    end if;
    return member;
end $$;

-- An administrator only touches the password of someone who works nowhere else. If not, they could
-- get into the other companies. The application doesn't say why, but this is the only reason, so whoever
-- asks finds out (docs/duvidas-at.md, 5.9).
create function person_only_here(p_user uuid) returns memberships language plpgsql as $$
declare
    member memberships;
    signs_in boolean;
begin
    -- `accept_invite` waits for this one.
    perform from sign_ins where user_id = p_user for update;
    signs_in := found;
    member := active_member(p_user);
    if not signs_in then
        raise exception 'the person has no way to sign in yet'
            using errcode = 'restrict_violation', constraint = 'access_of_who_signs_in';
    end if;
    if exists (
        select from memberships
        where user_id = p_user and company_id <> current_company() and removed_at is null
    ) then
        raise exception 'only whoever runs the installation can do this'
            using errcode = 'restrict_violation', constraint = 'access_only_here';
    end if;
    return member;
end $$;

-- Someone who can't sign in doesn't count, and neither does someone who still has to use the code of
-- `reset_access`.
create function keep_an_admin() returns void language plpgsql as $$
begin
    if not exists (
        select from memberships m join sign_ins i on i.user_id = m.user_id
        where m.company_id = current_company() and m.role = 'admin' and m.removed_at is null
            and i.password_hash is not null
    ) then
        raise exception 'the company needs an administrator'
            using errcode = 'restrict_violation', constraint = 'access_keeps_an_admin';
    end if;
end $$;

create function add_invitation(
    p_company uuid, p_created_by uuid, p_code bytea, p_member_code text, p_name text, p_role text
) returns void language plpgsql as $$
begin
    -- 3.3.6. The person would only find out after choosing a password.
    if exists (
        select from memberships
        where company_id = p_company and lower(code) = lower(p_member_code)
    ) then
        raise exception 'the code of the user is taken'
            using errcode = 'restrict_violation', constraint = 'memberships_code';
    end if;
    -- The one that was lost.
    delete from access_codes
        where company_id = p_company and lower(member_code) = lower(p_member_code)
            and used_at is null;
    insert into access_codes (code_hash, company_id, created_by, member_code, name, role, ends_at)
        values (p_code, p_company, p_created_by, p_member_code, p_name, p_role,
            now() + interval '72 hours');
end $$;

create function invite(p_code bytea, p_member_code text, p_name text, p_role text) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform current_admin();
    perform lock_who_asks(null);
    perform add_invitation(current_company(), (current_session()).person, p_code, p_member_code,
        p_name, p_role);
    perform log_admin('invited a person',
        jsonb_build_object('user_code', p_member_code, 'role', p_role));
end $$;

-- Locks a person of the company before changing what they are there. The codes that they made could bring
-- them back.
create function end_codes_from(p_user uuid) returns void language plpgsql as $$
begin
    perform from sign_ins where user_id = p_user for update;
    perform lock_codes(p_user, null);
    delete from access_codes
        where company_id = current_company() and created_by = p_user and used_at is null;
end $$;

create function change_member(p_user uuid, p_name text, p_role text) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    if p_role <> 'admin' then
        perform end_codes_from(p_user);
    end if;
    member := active_member(p_user);
    -- Before the change, which may be to the administrator who is asking.
    perform log_admin('changed a person',
        jsonb_build_object('user_code', member.code, 'role', p_role));
    update memberships set name = p_name, role = p_role
        where company_id = current_company() and user_id = p_user;
    perform keep_an_admin();
end $$;

create function remove_member(p_user uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    perform end_codes_from(p_user);
    -- The ones that this company offered them. They would still work outside of it.
    delete from access_codes
        where company_id = current_company() and user_id = p_user and used_at is null;
    member := active_member(p_user);
    perform log_admin('removed a person', jsonb_build_object('user_code', member.code));
    update memberships set removed_at = now()
        where company_id = current_company() and user_id = p_user;
    perform keep_an_admin();
end $$;

-- A code for someone who forgot the password (3.1.1). It ends nothing: the old password and the sessions
-- go on until the code is used. If someone else may know the password, it takes `reset_access`.
create function offer_recovery(p_user uuid, p_code bytea) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    -- Whoever has a session changes their own password with the old one, in `change_password`.
    if p_user = (current_session()).person then
        raise exception 'nobody makes a code for themselves'
            using errcode = 'restrict_violation', constraint = 'access_of_someone_else';
    end if;
    perform lock_who_asks(p_user);
    member := person_only_here(p_user);
    -- The one that was lost, but not one from whoever runs the installation.
    perform lock_codes(p_user, null);
    delete from access_codes
        where company_id = current_company() and user_id = p_user and used_at is null;
    perform log_admin('offered a code to recover the access',
        jsonb_build_object('user_code', member.code));
    insert into access_codes (code_hash, company_id, created_by, user_id, ends_at) values (
        p_code, current_company(), (current_session()).person, p_user, now() + interval '24 hours'
    );
end $$;

-- 3.1.1: "sempre que houver necessidade". The person signs in again, but only to change the password, and
-- has to know the old one.
create function require_new_password(p_user uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    member memberships;
begin
    perform current_admin();
    member := person_only_here(p_user);
    perform lock_codes(p_user, null);
    -- Before the change, which may be to the administrator who is asking.
    perform log_admin('required a new password', jsonb_build_object('user_code', member.code));
    perform demand_new_password(p_user);
end $$;

create function change_company(
    p_name text, p_address text, p_city text, p_postal_code text, p_time_zone text
) returns void language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform current_admin();
    update companies set name = p_name, address = p_address, city = p_city,
        postal_code = p_postal_code, time_zone = p_time_zone
        where id = current_company();
    perform log_admin('changed the company', '{}');
end $$;

---------------------------------------------------------------------------------------------------
-- For whoever runs the installation, with a command in the server. The application can't call these,
-- or it could take the place of anyone.

-- For a company without administrators, or whose first one lost the code.
create function invite_administrator(
    p_company uuid, p_code bytea, p_member_code text, p_name text
) returns void language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform from companies where id = p_company for no key update;
    if not found then
        raise exception 'there is no such company'
            using errcode = 'restrict_violation', constraint = 'access_of_a_company';
    end if;
    perform add_invitation(p_company, null, p_code, p_member_code, p_name, 'admin');
    perform log_access(p_company, null, 'invited a person',
        jsonb_build_object('user_code', p_member_code, 'role', 'admin'));
end $$;

create function create_company(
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
    return company;
end $$;

-- For someone whose password may be known by someone else, or who forgot it and can't ask an
-- administrator. The old password isn't good for anything any more, what was open ends, and so do the
-- codes from before, for this person and from them. If the one to keep out is an administrator of the same
-- company, remove them first, because an administrator can always make another code. If the account was of
-- an administrator, see in `audit_log` who came in with codes from it.
create function reset_access(p_login text, p_code bytea) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    person uuid;
begin
    update sign_ins set password_hash = null where login = lower(p_login)
        returning user_id into person;
    if not found then
        raise exception 'nobody signs in with this name'
            using errcode = 'restrict_violation', constraint = 'access_of_a_login';
    end if;
    perform end_access(person);
    insert into access_codes (code_hash, user_id, ends_at)
        values (p_code, person, now() + interval '24 hours');
    perform log_person(person, 'offered a code to recover the access');
end $$;

-- The same as `require_new_password`, in any company. The old password still works to choose another one,
-- so it isn't for one that someone else may know: that takes `reset_access`.
create function expire_password(p_login text) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    person uuid;
begin
    select user_id into person from sign_ins where login = lower(p_login) for update;
    if not found then
        raise exception 'nobody signs in with this name'
            using errcode = 'restrict_violation', constraint = 'access_of_a_login';
    end if;
    perform demand_new_password(person);
    perform log_person(person, 'required a new password');
end $$;

-- What the functions above ask for: the companies, and the names that people sign in with. A company
-- without anyone has one row.
create function installation_people() returns table (
    company_id uuid, company_name text, nif text, login text, user_code text, name text, role text,
    has_left boolean
) language sql stable security definer set search_path = public, pg_temp as $$
    select c.id, c.name, c.nif, i.login, m.code, m.name, m.role, m.removed_at is not null
    from companies c
        left join memberships m on m.company_id = c.id
        left join sign_ins i on i.user_id = m.user_id
    order by c.name, c.id, lower(m.code)
$$;

-- For the daily check, which then sees one company at a time.
create function companies_to_check() returns setof uuid
    language sql stable security definer set search_path = public, pg_temp as $$
    select id from companies order by id
$$;

do $$
declare
    name regprocedure;
begin
    for name in select oid from pg_proc where proowner = 'open_fatura_access'::regrole loop
        execute format('revoke execute on function %s from public', name);
    end loop;
end $$;
grant execute on function
    sign_in_parameters, sign_in, use_session, end_session, change_password, my_companies,
    about_code, join_company, accept_invite, recover_access, forget_old_access, current_session,
    invite, change_member, remove_member, offer_recovery, require_new_password, change_company
    to open_fatura_app;
grant execute on function
    create_company, expire_password, installation_people, invite_administrator, reset_access
    to open_fatura_owner;
grant execute on function companies_to_check to open_fatura_checks;

reset role;
revoke create on schema public from open_fatura_access;
