-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An administrator runs this in each Postgres server, and then creates the database:
--
--     create database open_fatura owner open_fatura_owner;
--
-- Whoever runs it without being a superuser needs CREATEROLE and CREATEDB, and this before creating the
-- database, with their own account in the place of `installer`:
--
--     grant open_fatura_owner to installer with inherit false, set true;
--
-- It can run again, and has to when a new version needs another account. The migrations say so.
--
-- No account can be a superuser or have BYPASSRLS, because the separation between companies doesn't
-- apply to those.

do $$
declare
    account text;
begin
    foreach account in array array[
        -- Creates and changes the tables. Only the migrations use it, and whoever runs the
        -- installation, to create a company.
        'open_fatura_owner',
        -- What the application uses. It can't change issued documents.
        'open_fatura_app',
        -- Checks the documents of every company, one at a time. It can't issue anything.
        'open_fatura_checks'
    ] loop
        if not exists (select from pg_roles where rolname = account) then
            execute format('create role %I login', account);
        end if;
    end loop;
    -- Owns the functions that know who works in each company. Nobody can connect with it.
    if not exists (select from pg_roles where rolname = 'open_fatura_access') then
        create role open_fatura_access;
    end if;
end $$;
alter role open_fatura_access nologin;

-- The migrations create those functions. The policies for an account also apply to whoever inherits
-- from it, so without `inherit false` the owner of the tables would see every company.
grant open_fatura_access to open_fatura_owner with inherit false, set true;

-- What the application asks with can be a name that someone wrote, and that may be a password in the
-- wrong place. This keeps it out of the log of Postgres, even when the log has every query. Only a
-- superuser can change the second one. Without one, leave the parameters out of the log of the whole server.
alter role open_fatura_app set log_parameter_max_length_on_error = 0;
do $$
begin
    alter role open_fatura_app set log_parameter_max_length = 0;
exception when insufficient_privilege then
    raise warning 'only a superuser can keep the parameters of open_fatura_app out of the log';
end $$;
