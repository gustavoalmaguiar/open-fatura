-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Only the first PDF of a receipt is the original, as with the documents. The log keeps them apart, because whoever
-- asks for a receipt or a draft chooses its identifier, and both can have the same one.

create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt'
    );

create unique index audit_log_receipt_originals on audit_log (company_id, document_id)
    where action = 'printed the original receipt';

create function is_receipt_printed(p_receipt uuid) returns boolean language sql stable
    return exists (
        select from audit_log where company_id = current_company() and document_id = p_receipt
            and action = 'printed the original receipt'
    );
revoke execute on function is_receipt_printed from public;
grant execute on function is_receipt_printed to open_fatura_app;
