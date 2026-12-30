-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Closing a failure is what lets a company issue again. The law asks for a technical report by whoever makes the program
-- (Decreto-Lei n.º 28/2019, article 11(2)(c)), and that paragraph doesn't speak of this table. It's our rule that a row here
-- is written twice at most: when something is found, and when it's closed.

create function keep_failure() returns trigger language plpgsql set search_path = public, pg_temp as $$
declare
    of_closing constant text[] := '{closed_at,report}';
begin
    -- Any other column, also the ones that don't exist yet.
    if old.closed_at is not null or new.closed_at is null
        or to_jsonb(new) - of_closing is distinct from to_jsonb(old) - of_closing
    then
        raise exception 'a failure only changes once, to be closed' using errcode = 'restrict_violation';
    end if;
    -- Nobody could write it later. What counts as a space depends on the collation.
    if new.report collate pg_c_utf8 !~ '\S' then
        raise exception 'a failure is only closed with a report' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger only_to_close before update on integrity_failures
    for each row execute function keep_failure();
