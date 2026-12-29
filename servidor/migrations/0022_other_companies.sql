-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The rules by `company_id` only show the rows of one company. The daily check also has to know if there are
-- others, because each company has its own database (0016_one_company.sql). It only gets to know how many.

do $$
declare
    name text;
begin
    foreach name in array array[
        'series', 'documents', 'document_lines', 'cancellations', 'receipts', 'receipt_lines',
        'receipt_payments', 'receipt_withholdings', 'receipt_cancellations', 'audit_log',
        'integrity_failures'
    ] loop
        execute format('grant select (company_id) on %I to open_fatura_access', name);
        execute format(
            'create policy counts_other_companies on %I for select to %I using (true)',
            name, 'open_fatura_access'
        );
    end loop;
end $$;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;
-- The tables with rows of a company that isn't in `companies`, or of none.
create function rows_of_other_companies() returns table (table_name text, how_many bigint)
    language sql stable security definer set search_path = public, pg_temp as $$
    select name, count(*) from (
        select 'series' as name, company_id from series
        union all select 'documents', company_id from documents
        union all select 'document_lines', company_id from document_lines
        union all select 'cancellations', company_id from cancellations
        union all select 'receipts', company_id from receipts
        union all select 'receipt_lines', company_id from receipt_lines
        union all select 'receipt_payments', company_id from receipt_payments
        union all select 'receipt_withholdings', company_id from receipt_withholdings
        union all select 'receipt_cancellations', company_id from receipt_cancellations
        union all select 'audit_log', company_id from audit_log
        union all select 'integrity_failures', company_id from integrity_failures
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;
revoke execute on function rows_of_other_companies from public;
grant execute on function rows_of_other_companies to open_fatura_checks;
reset role;
revoke create on schema public from open_fatura_access;
