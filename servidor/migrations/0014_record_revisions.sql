-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whoever saves a customer or a product says which revision they had, as with drafts, so that nobody puts back
-- an address that someone else already corrected. The application can't write it.
alter table customers add column revision bigint not null default 1;
alter table products add column revision bigint not null default 1;

-- It counts what someone writes. The first document only locks the record, and that can't refuse the work of
-- whoever has it open. A new column counts too, unless it's added here.
create function count_record_change() returns trigger language plpgsql as $$
declare
    others text[] := array['has_documents', 'revision'];
begin
    new.revision := old.revision
        + case when to_jsonb(new) - others = to_jsonb(old) - others then 0 else 1 end;
    return new;
end $$;
create trigger counts_revisions before update on customers
    for each row execute function count_record_change();
create trigger counts_revisions before update on products
    for each row execute function count_record_change();
