-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An administrator creates a series in the screen. Until now it took a command of whoever runs the program, and a new
-- company waited for them.
--
-- A series never goes away, and its code is never used again (Despacho n.º 8632/2014, 1.8 and 1.9). So the application
-- creates one with a function, and doesn't write in the table.
revoke insert on series from open_fatura_app;
-- Whoever issues waits for the series, and Postgres only lets someone lock a row if they could change it. So the right to
-- change `closed_at` stays, and the row never changes: locking doesn't look at the second part.
create policy only_functions_change_it on series as restrictive for update to open_fatura_app
    using (true) with check (false);

-- The only place that creates one, for the command and for the screen. The daily check compares what the log says with the
-- series, so both are written here. Without a code from the AT, the series gets one that says that it's for training. At
-- random, because a copy that was put back doesn't know the ones that were made after it.
create function add_series(
    p_id uuid,
    p_user_code text,
    p_kind text,
    p_code text,
    p_validation_code text,
    p_cash_vat boolean,
    p_recovers_year smallint,
    p_certificate integer
) returns void language sql as $$
    insert into series (company_id, id, kind, code, validation_code, cash_vat, recovers, recovers_year, certificate)
        values (
            current_company(), p_id, p_kind, p_code,
            coalesce(
                p_validation_code,
                'FORMACAO' || p_kind || upper(substr(replace(gen_random_uuid()::text, '-', ''), 1, 12))
            ),
            p_cash_vat, case when p_recovers_year is not null then 'duplicates' end, p_recovers_year, p_certificate
        );
    -- The names are the ones of the columns.
    insert into audit_log (company_id, user_code, action, details)
        select company_id, p_user_code, 'created a series', jsonb_build_object(
            'series_id', id, 'kind', kind, 'code', code, 'training', training, 'validation_code', validation_code,
            'cash_vat', cash_vat, 'recovers', recovers, 'recovers_year', recovers_year, 'certificate', certificate
        )
        from series where company_id = current_company() and id = p_id;
$$;
revoke execute on function add_series from public;

-- The log of a big company has millions of rows, and the screen asks for this one each time.
create index audit_log_copies on audit_log (company_id, at) where action = 'put back a copy';

-- What the codes of a company that was put back from a copy have in the middle, such as `-R0105143055`: the month, the day,
-- the hour, the minute and the second of that, in UTC, which has no hour twice. The database that was lost is from before that
-- second, so it never used one. With the minute alone, the same copy put back twice in a row would give one again.
--
-- `is_certain` is false if the clock was behind when the copy was put back, or if an older version did it and nobody looked. No
-- rows if there was never a copy.
create function codes_after_a_copy(out stamp text, out is_certain boolean) returns setof record language sql stable as $$
    select to_char(r.at at time zone 'UTC', '"-R"MMDDHH24MISS'), coalesce((
            select (a.details ->> 'clock_is_right')::boolean from audit_log a
            where a.company_id = r.company_id and a.action = 'put back a copy'
                and a.details ->> 'number' = r.number::text
            order by a.at desc limit 1
        ), false)
    from restorations r where r.company_id = current_company()
    order by r.number desc limit 1;
$$;

-- Creates it if nothing is wrong, and gives everything that is. The company is the one of the session, and nobody can say
-- another. Asking again with the same identifier changes nothing.
create function create_series(
    p_id uuid, p_kind text, p_code text, p_confirms_never_used boolean, p_certificate integer
) returns jsonb language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    there series;
    already text;
    copy record;
    asks boolean;
    problems jsonb := '[]';
begin
    perform session_code();
    -- Whoever does the same waits, and so does whoever puts back a copy, which closes them all.
    perform from companies where id = company for no key update;
    -- After waiting, because someone may have removed them in the meantime.
    if (current_session()).role is distinct from 'admin' then
        raise exception 'only an administrator can do this'
            using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
    end if;
    select * into there from series where company_id = company and id = p_id;
    if found then
        -- Nobody asks here for one of the cash accounting scheme, or for recovered documents.
        if there.closed_at is null and not there.cash_vat and there.recovers is null
            and (there.kind, there.code) = (p_kind, p_code) then
            return problems;
        end if;
        raise exception 'this series was already created, as another one'
            using errcode = 'restrict_violation', constraint = 'series_created_once';
    end if;
    -- The same as the index and the trigger of the table, which say one thing at a time. The AT ignores upper and lower case.
    if exists (
        select from series where company_id = company and kind = p_kind and lower(code) = lower(p_code)
        union all
        select from documents
        where company_id = company and recovers_number is not null
            and lower(split_part(recovers_number, '/', 1)) = lower(p_kind || ' ' || p_code)
    ) then
        problems := problems || jsonb_build_object('problem', 'taken');
    end if;
    -- One that takes the same documents is enough, and nobody can delete the second one. Two people can ask with different codes
    -- at the same time. Whoever wants more than one has the command.
    select code into already from series
        where company_id = company and kind = p_kind and closed_at is null and not cash_vat and recovers is null
        order by code limit 1;
    if already is not null then
        problems := problems || jsonb_build_object('problem', 'already_open', 'value', already);
    end if;
    -- The copy doesn't know the ones that were used after it. Only a code with its second is new for certain.
    select * into copy from codes_after_a_copy();
    asks := copy.stamp is not null and not (copy.is_certain and strpos(upper(p_code), copy.stamp) > 0);
    if asks and not p_confirms_never_used then
        problems := problems || jsonb_build_object('problem', 'never_used');
    end if;
    if problems <> '[]' then
        return problems;
    end if;
    perform add_series(p_id, session_code(), p_kind, p_code, null, false, null, p_certificate);
    -- Also if they were asked and didn't have to be. It's all that there is of what the person said.
    if copy.stamp is not null and p_confirms_never_used then
        insert into audit_log (company_id, user_code, action, details)
            values (company, session_code(), 'confirmed that a code was never used', jsonb_build_object('series_id', p_id));
    end if;
    return problems;
end $$;
revoke execute on function create_series from public;
grant execute on function create_series to open_fatura_app;
