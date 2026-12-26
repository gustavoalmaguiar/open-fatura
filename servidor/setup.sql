-- SPDX-License-Identifier: AGPL-3.0-or-later
-- An administrator runs this once in each Postgres server, and then creates the database:
--
--     create database open_fatura owner open_fatura_owner;
--
-- Neither account can be a superuser or have BYPASSRLS, because the separation between companies
-- doesn't apply to those.

-- Creates and changes the tables. Only the migrations use it.
create role open_fatura_owner login;
-- What the application uses. It can't change issued documents.
create role open_fatura_app login;
