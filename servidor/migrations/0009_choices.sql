-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What someone has to choose, or to see again, before an invoice is issued. The law is Despacho n.º
-- 8632/2014, unless it says otherwise.

-- Without a customer, a draft could be for a final consumer or for someone that nobody chose yet, and
-- it would be issued either way. Now someone has to say that it's for a final consumer. Nobody knows
-- which of the two the older drafts are, so they have to be chosen again.
alter table drafts
    add column final_consumer boolean not null default false,
    -- In a note, the customer is always the one of the invoice.
    add constraint one_customer check (
        not final_consumer or num_nonnulls(customer_id, corrects_document_id) = 0
    );

create function customer_is_missing(p_customer uuid, p_final_consumer boolean, p_corrects uuid)
    returns boolean language sql immutable
    return p_customer is null and not p_final_consumer and p_corrects is null;

-- The application refuses it before signing. This is for whatever saves a document in another way. It
-- runs with the privileges of the owner of the tables, because whoever deletes a draft may not be able
-- to read documents. The owner still only sees the current company.
create function refuse_missing_customer() returns trigger
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    if customer_is_missing(old.customer_id, old.final_consumer, old.corrects_document_id) and exists (
        select from documents where company_id = current_company() and id = old.id
    ) then
        raise exception 'nobody chose the customer' using errcode = 'restrict_violation';
    end if;
    return old;
end $$;
revoke execute on function refuse_missing_customer from public;
create trigger issued_with_a_customer before delete on drafts
    for each row execute function refuse_missing_customer();

-- What `Draft` has besides `draft_json`.
create function shown_draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select draft_json(d.id) || jsonb_build_object(
            'customer_missing',
                customer_is_missing(d.customer_id, d.final_consumer, d.corrects_document_id),
            -- The local day, as in `lock_series`. Whoever reviews a draft without a date just before
            -- midnight and issues it just after has to see it again.
            'today', case when d.date is null then (
                select to_char(statement_timestamp() at time zone c.time_zone, 'YYYY-MM-DD')
                from companies c where c.id = current_company()
            ) end
        )
        from drafts d
        where d.company_id = current_company() and d.id = p_draft
    );
