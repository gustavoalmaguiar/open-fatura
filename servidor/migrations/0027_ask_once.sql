-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The rules of each table ask who is working, many times in a transaction, and each time they also asked if this is a
-- copy that was put back (0026_restored_copies.sql). That doesn't change until the transaction ends, so for reading it's
-- only asked once. Whatever a person changes, and whatever is issued, still asks the table each time.

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

create function is_still_same_database() returns boolean language plpgsql as $$
begin
    if current_setting('open_fatura.same_database', true) = 'yes' then
        return true;
    end if;
    if not is_same_database() then
        return false;
    end if;
    perform set_config('open_fatura.same_database', 'yes', true);
    return true;
end $$;
revoke execute on function is_still_same_database from public;

-- As in `0026_restored_copies.sql`, but for that.
create or replace function live_session(p_session bytea)
    returns table (id uuid, user_id uuid, login text, must_change boolean) language sql stable as $$
    select s.id, s.user_id, i.login, i.must_change
    from sessions s join sign_ins i on i.user_id = s.user_id
    where s.token_hash = p_session and s.ended_at is null and s.ends_at > now()
        and is_still_same_database()
$$;

-- As in `0007_access.sql`, but for forgetting the answer first, so that the session asks the table.
create or replace function current_admin() returns void language plpgsql as $$
begin
    perform set_config('open_fatura.same_database', '', true);
    perform current_session();
    perform from companies where id = current_company() for no key update;
    -- Again, because someone may have removed them in the meantime.
    if (current_session()).role <> 'admin' then
        raise exception 'only an administrator can do this'
            using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
    end if;
end $$;

reset role;
revoke create on schema public from open_fatura_access;

-- As in `0008_people_issue.sql`, but for the same.
create or replace function may_write() returns boolean language plpgsql stable as $$
begin
    perform set_config('open_fatura.same_database', '', true);
    if (current_session()).role = 'reader' then
        raise exception 'this person only reads'
            using errcode = 'insufficient_privilege', constraint = 'needs_to_write';
    end if;
    return true;
end $$;

-- Someone also joins with a code, without going through any of those.
create trigger not_in_a_copy before insert or update on memberships
    for each row execute function refuse_in_a_copy();
