-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Each amount that a customer withheld says which document it's of. Without that, nobody can say afterwards how much
-- came in for each invoice, and an issued receipt never changes.

-- Only a build made for trying it out could have one without it, and the hash of the receipt covers it.
do $$
begin
    alter table receipt_withholdings add column document_id uuid not null;
exception when not_null_violation then
    raise exception 'this database has receipts that don''t say which document something was withheld of'
        using errcode = 'restrict_violation', constraint = 'withholdings_have_a_document';
end $$;

-- The lines come after the withholdings.
alter table receipt_withholdings add foreign key (company_id, receipt_id, document_id)
    references receipt_lines (company_id, receipt_id, document_id) deferrable initially deferred;

-- As `check_receipt_lines`: the application checks it before, and this is for whatever saves a receipt in another way.
create function check_withheld_lines() returns trigger language plpgsql as $$
begin
    if exists (
        select from added l
        where l.amount < (
            select sum(w.amount) from receipt_withholdings w
            where w.company_id = current_company() and w.receipt_id = l.receipt_id
                and w.document_id = l.document_id
        )
    ) then
        raise exception 'more was withheld of a document than what the receipt settles'
            using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create trigger withholds_what_it_settles after insert on receipt_lines
    referencing new table as added
    for each statement execute function check_withheld_lines();
