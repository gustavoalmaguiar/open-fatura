-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Cancelling only says that the original came back if there was one. Until now the log always said it, even when
-- nobody had ever taken it.

-- What the log keeps about the original of something that is cancelled. It can't stay with the customer (AT,
-- frequently asked question 2764), and only the first PDF is the original (0006_print.sql).
create function said_of_original(p_id uuid) returns jsonb language sql stable
    return case when exists (
        select from audit_log
        where company_id = current_company() and document_id = p_id and action = 'printed the original'
    ) then jsonb_build_object('confirmed', 'the customer doesn''t have the original')
    else jsonb_build_object('original', 'nobody took it') end;

-- The two as before, except for that.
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
        ) || said_of_original(cancellation.document_id));
end $$;

create or replace function cancel_receipt(p_cancellation jsonb) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    cancellation receipt_cancellations := jsonb_populate_record(
        null::receipt_cancellations,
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
        raise exception 'only an administrator can cancel a receipt'
            using errcode = 'restrict_violation';
    end if;
    insert into receipt_cancellations select cancellation.*;
    insert into audit_log (company_id, user_code, action, details)
        values (company, cancellation.user_code, 'cancelled a receipt', jsonb_build_object(
            'document_id', cancellation.receipt_id,
            'content_hash', encode(cancellation.content_hash, 'hex')
        ) || said_of_original(cancellation.receipt_id));
end $$;
