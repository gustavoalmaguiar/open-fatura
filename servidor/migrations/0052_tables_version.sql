-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An older version of the program takes what a newer one wrote for something that was changed, and stops the company. So the
-- tables say which migration they are of, and the program compares it with its own. It's a number that anyone can read, with
-- no privileges of its own. Every migration from now on makes this again, with its own number.
create function tables_version() returns bigint language sql immutable as 'select 52::bigint';
grant execute on function tables_version to open_fatura_app, open_fatura_checks, open_fatura_access;
