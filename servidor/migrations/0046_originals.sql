-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whether the original of a document is out (Despacho n.º 8632/2014, 2.2.15), as `is_receipt_printed` says of a receipt.
-- Whoever prints, shows or cancels one asks here, so none of them can miss another way for it to leave.
create function is_document_printed(p_document uuid) returns boolean language sql stable
    return exists (
        select from audit_log where company_id = current_company() and document_id = p_document
            and action = 'printed the original'
    );
revoke execute on function is_document_printed from public;
grant execute on function is_document_printed to open_fatura_app;

-- As in `0031_recovered_documents.sql`, but it asks there.
create or replace function cancel_document(p_cancellation jsonb) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    cancellation cancellations := jsonb_populate_record(
        null::cancellations,
        p_cancellation || jsonb_build_object(
            'company_id', company,
            'saved_at', to_timestamp((p_cancellation ->> 'saved_at')::bigint),
            'content_hash', '\x' || (p_cancellation ->> 'content_hash')
        )
    );
begin
    perform session_code();
    if cancellation.saved_at not between date_trunc('second', transaction_timestamp())
        and clock_timestamp()
    then
        raise exception 'the time isn''t the one of this transaction'
            using errcode = 'restrict_violation';
    end if;
    if not exists (
        select from memberships
        where company_id = current_company() and code = cancellation.user_code
            and role = 'admin' and removed_at is null
    ) then
        raise exception 'only an administrator can cancel a document'
            using errcode = 'restrict_violation';
    end if;
    insert into cancellations select cancellation.*;
    insert into audit_log (company_id, user_code, action, details)
        values (company, cancellation.user_code, 'cancelled a document', jsonb_build_object(
            'document_id', cancellation.document_id,
            'content_hash', encode(cancellation.content_hash, 'hex')
        ) || said_of_original(
            is_document_printed(cancellation.document_id),
            coalesce((p_cancellation ->> 'original_is_back')::boolean, false)
        ) || coalesce((
            select jsonb_build_object('original', 'the customer has ' || d.recovers_number)
            from documents d
            where d.company_id = company and d.id = cancellation.document_id and d.recovers_number is not null
                and not coalesce((p_cancellation ->> 'original_is_back')::boolean, false)
        ), '{}'));
end $$;
