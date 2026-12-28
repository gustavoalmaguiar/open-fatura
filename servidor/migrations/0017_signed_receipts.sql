-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Receipts are signed, as every other document. Despacho n.º 8632/2014, 1.1, leaves them out, but on
-- 28 December 2026 the AT answered that they follow the same rules since Decreto-Lei n.º 28/2019
-- (docs/duvidas-at.md, 5.6).

-- Only a build made for trying it out could issue one without a signature. A series can't have both kinds, and an
-- issued receipt never changes, so whoever has one starts again.
do $$
begin
    alter table receipts
        add column signature text not null check (length(signature) = 172),
        add column key_version integer not null check (key_version > 0);
exception when not_null_violation then
    raise exception 'this database has receipts without a signature, and nobody can sign them now'
        using errcode = 'restrict_violation', constraint = 'receipts_are_signed';
end $$;

-- As before, and with the signature of the receipt before this one in the series, which this one covers.
create or replace function issued_receipt_json(p_receipt uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'receipt', receipt_json(r),
            'previous_signature', (
                select p.signature from receipts p
                where p.company_id = current_company() and p.series_id = r.series_id
                    -- Worked out apart, or Postgres would read every receipt, as in `issued_json`.
                    and p.number = (select r.number - 1)
                -- If someone made two with the same number, whoever counts them says so. An error here would hide it.
                limit 1
            ),
            'logged', (
                select coalesce(a.details ->> 'content_hash', '') from audit_log a
                where a.company_id = current_company() and a.document_id = p_receipt
                    and a.action = 'issued a receipt'
            ),
            'cancellation', (
                select to_jsonb(c) || jsonb_build_object(
                    'saved_at', epoch(c.saved_at), 'content_hash', encode(c.content_hash, 'hex')
                )
                from receipt_cancellations c
                where c.company_id = current_company() and c.receipt_id = r.id
            ),
            'logged_cancellation', (
                select coalesce(a.details ->> 'content_hash', '') from audit_log a
                where a.company_id = current_company() and a.document_id = p_receipt
                    and a.action = 'cancelled a receipt'
            )
        )
        from receipts r
        where r.company_id = current_company() and r.id = p_receipt
    );

-- The same as before, but it also says which key signed the receipt.
drop function issue_receipt;
create function issue_receipt(p_receipt jsonb, p_public_key bytea) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    receipt receipts := jsonb_populate_record(
        null::receipts,
        p_receipt || jsonb_build_object(
            'company_id', company,
            'saved_at', to_timestamp((p_receipt ->> 'saved_at')::bigint),
            'content_hash', '\x' || (p_receipt ->> 'content_hash')
        )
    );
    owner jsonb;
begin
    perform session_code();
    if receipt.saved_at not between date_trunc('second', transaction_timestamp())
        and clock_timestamp()
    then
        raise exception 'the time isn''t the one of this transaction'
            using errcode = 'restrict_violation';
    end if;
    owner := jsonb_build_object('company_id', company, 'receipt_id', receipt.id);
    insert into receipts select receipt.*;
    insert into receipt_payments
        select line.*
        from jsonb_array_elements(p_receipt -> 'payments') with ordinality as item(value, place),
            jsonb_populate_record(
                null::receipt_payments,
                item.value || owner || jsonb_build_object('line_number', item.place)
            ) as line;
    insert into receipt_withholdings
        select line.*
        from jsonb_array_elements(p_receipt -> 'withholdings') with ordinality as item(value, place),
            jsonb_populate_record(
                null::receipt_withholdings,
                item.value || owner || jsonb_build_object('line_number', item.place)
            ) as line;
    insert into receipt_lines
        select line.*
        from jsonb_array_elements(p_receipt -> 'lines') with ordinality as item(value, place),
            jsonb_populate_record(
                null::receipt_lines,
                item.value || owner || jsonb_build_object('line_number', item.place)
            ) as line;
    if not found then
        raise exception 'a receipt needs lines' using errcode = 'restrict_violation';
    end if;
    insert into audit_log (company_id, user_code, action, details)
        values (company, receipt.user_code, 'issued a receipt', jsonb_build_object(
            'document_id', receipt.id, 'content_hash', encode(receipt.content_hash, 'hex')
        ));
    -- Nothing here waits for anyone else after this one, so two documents never wait for each other.
    perform claim_key(receipt.key_version, p_public_key);
end $$;
revoke execute on function issue_receipt from public;
grant execute on function issue_receipt to open_fatura_app;
