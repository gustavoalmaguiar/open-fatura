-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One company in each database. The AT doesn't accept that companies share a database or tables
-- (docs/duvidas-at.md, 4.4). The rules by `company_id` stay: if the program ever connects to the wrong
-- database, the company that it asks for isn't there, and it gets nothing.

-- An index sees every row, whoever creates it. The owner of the tables only sees one company at a time, and
-- would count none.
do $$
begin
    create unique index only_one_company on companies ((true));
exception when unique_violation then
    raise exception 'this database has more than one company, and each one needs a database of its own'
        using errcode = 'restrict_violation', constraint = 'only_one_company';
end $$;
