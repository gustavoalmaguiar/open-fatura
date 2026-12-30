-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What was sent by email of each document and of each receipt. The row is there before anyone speaks with the mail server,
-- so whatever happens next, nobody loses track of an original that may be out. Then it only gets the answer, and maybe who
-- said that it went to the wrong person. Neither the message nor the PDF is here: both can be made again.
--
-- The address says who got it, so it's kept with the document. When nothing asks for it any longer it can be erased, and only
-- it (RGPD, article 5(1)(e)): see `address_kept_until`. One that got a document by mistake is of someone who isn't a
-- customer, and goes sooner.

create table sent_emails (
    company_id uuid not null,
    -- The one that the screen chose. Asking again with the same one never sends another.
    id uuid not null,
    document_id uuid,
    receipt_id uuid,
    -- Of the document, because its address is kept for as long.
    document_date date not null,
    -- What the customer had agreed to (Decreto-Lei n.º 28/2019, article 14).
    customer_id uuid not null,
    revision bigint not null,
    -- Where it went. Null only if it was erased.
    email text check (length(email) <= 254),
    -- A document for training never goes to the customer. It goes to the company itself.
    is_test boolean not null,
    is_original boolean not null,
    user_code text not null,
    at timestamptz not null,
    -- What the mail server said. Null while nobody knows, and then it may have gone: see `is_being_sent`.
    outcome text check (outcome in ('accepted', 'refused', 'unknown')),
    because text check (because in ('address', 'later', 'message', 'installation')),
    -- For whoever runs the program. Never the words of the mail server, nor an address.
    detail text check (length(detail) between 1 and 500),
    mistake_by text,
    mistake_at timestamptz,
    erased_by text,
    erased_at timestamptz,
    foreign key (company_id, customer_id, revision) references customer_emails,
    foreign key (company_id, receipt_id) references receipts,
    foreign key (company_id, document_id) references documents,
    primary key (company_id, id),
    constraint of_one_document check (num_nonnulls(document_id, receipt_id) = 1),
    constraint says_why_it_did_not_go check (
        num_nonnulls(because, detail) = case when outcome = 'refused' then 2 else 0 end
    ),
    constraint a_mistake_as_a_whole check (num_nonnulls(mistake_by, mistake_at) <> 1),
    constraint erased_as_a_whole check (
        num_nonnulls(erased_by, erased_at) = case when email is null then 2 else 0 end
    )
);
-- There is only one original, whoever asks.
create unique index sent_emails_originals on sent_emails (company_id, document_id)
    where is_original and outcome is distinct from 'refused';
create unique index sent_emails_receipt_originals on sent_emails (company_id, receipt_id)
    where is_original and outcome is distinct from 'refused';
create index sent_emails_of_a_document on sent_emails (company_id, document_id);
create index sent_emails_of_a_receipt on sent_emails (company_id, receipt_id);
create index sent_emails_of_a_customer on sent_emails (company_id, customer_id);

-- The same rules as in the other tables of a company.
alter table sent_emails enable row level security;
alter table sent_emails force row level security;
create policy same_company on sent_emails using (company_id = current_company());
create policy needs_a_session on sent_emails as restrictive to open_fatura_app
    using ((select session_code()) is not null);
create policy readers_dont_add on sent_emails as restrictive for insert to open_fatura_app
    with check ((select may_write()));
create policy readers_dont_change on sent_emails as restrictive for update to open_fatura_app
    using ((select may_write()));
create policy readers_dont_delete on sent_emails as restrictive for delete to open_fatura_app
    using ((select may_write()));
create trigger never_goes_away before delete on sent_emails
    for each row execute function refuse_change();
create trigger never_emptied before truncate on sent_emails
    for each statement execute function refuse_change();
grant select on sent_emails to open_fatura_app;
grant insert (company_id, id, document_id, receipt_id, customer_id, revision, email),
    update (outcome, because, detail) on sent_emails to open_fatura_app;
-- For the two functions of an administrator.
grant select, update (email, mistake_by, mistake_at, erased_by, erased_at) on sent_emails to open_fatura_access;
do $$
begin
    execute format(
        'create policy counts_other_companies on sent_emails for select to %I using (true)',
        'open_fatura_access'
    );
end $$;

-- Whether someone is speaking with the mail server about it right now. The program gives up long before a minute, so after
-- that nobody waits any longer: the program stopped halfway, or lost the database.
create function waits_for_an_answer(p_outcome text, p_at timestamptz) returns boolean language sql volatile
    return p_outcome is null and p_at > clock_timestamp() - interval '1 minute';
create function is_document_being_sent(p_document uuid) returns boolean language sql volatile
    return exists (
        select from sent_emails where company_id = current_company() and document_id = p_document
            and waits_for_an_answer(outcome, at)
    );
create function is_receipt_being_sent(p_receipt uuid) returns boolean language sql volatile
    return exists (
        select from sent_emails where company_id = current_company() and receipt_id = p_receipt
            and waits_for_an_answer(outcome, at)
    );
revoke execute on function waits_for_an_answer, is_document_being_sent, is_receipt_being_sent from public;
grant execute on function waits_for_an_answer, is_document_being_sent, is_receipt_being_sent to open_fatura_app;
-- The rules of the table ask it for an administrator too.
grant execute on function waits_for_an_answer to open_fatura_access;

-- From this day on, nothing asks for the address any longer:
-- - ten whole years after the one of the document, as with everything that supports it (Decreto-Lei n.º 28/2019, article
--   19(1)). Until then, nobody has to erase it (RGPD, article 17(3)(b));
-- - after a mistake, three years, in which whoever was harmed can ask for compensation (Código Civil, article 498(1)).
--   Counted from when someone said it, which is what the program knows. No law says it for this: it's our reading.
create function address_kept_until(p_sent sent_emails) returns date language sql stable
    set search_path = public, pg_temp as $$
    select least(
        make_date(extract(year from p_sent.document_date)::integer + 11, 1, 1),
        ((p_sent.mistake_at at time zone c.time_zone)::date + interval '3 years')::date
    ) from companies c where c.id = p_sent.company_id
$$;
create function is_address_due(p_sent sent_emails) returns boolean language sql volatile
    set search_path = public, pg_temp as $$
    select (clock_timestamp() at time zone c.time_zone)::date >= address_kept_until(p_sent)
    from companies c where c.id = p_sent.company_id
$$;
revoke execute on function address_kept_until, is_address_due from public;
grant execute on function address_kept_until, is_address_due to open_fatura_app, open_fatura_access;

-- As in `0046_originals.sql` and `0021_receipt_originals.sql`, but the original can also leave by email. What the mail
-- server refused never left. What nobody knows may have.
create or replace function is_document_printed(p_document uuid) returns boolean language sql stable
    return exists (
        select from audit_log where company_id = current_company() and document_id = p_document
            and action = 'printed the original'
    ) or exists (
        select from sent_emails where company_id = current_company() and document_id = p_document
            and is_original and outcome is distinct from 'refused'
    );
create or replace function is_receipt_printed(p_receipt uuid) returns boolean language sql stable
    return exists (
        select from audit_log where company_id = current_company() and document_id = p_receipt
            and action = 'printed the original receipt'
    ) or exists (
        select from sent_emails where company_id = current_company() and receipt_id = p_receipt
            and is_original and outcome is distinct from 'refused'
    );

-- Whoever sends says which address the person saw, and it has to be the right one: of the company for training, and
-- otherwise the last one of the customer, if they accepted it. Everything else is worked out here. So not even a mistake in
-- the program sends a document for training to a customer.
create function follow_the_rules_of_an_email() returns trigger
    language plpgsql set search_path = public, pg_temp as $$
declare
    customer uuid;
    series uuid;
    is_cancelled boolean;
    last customer_emails;
    expected text;
begin
    -- It waits for whoever is cancelling, printing or sending the same one.
    if new.document_id is not null then
        perform from lock_document(new.document_id);
        select d.customer_id, d.series_id, d.date, exists (
                select from cancellations c where c.company_id = d.company_id and c.document_id = d.id
            ) into customer, series, new.document_date, is_cancelled
            from documents d where d.company_id = new.company_id and d.id = new.document_id;
        new.is_original := not is_document_printed(new.document_id);
    else
        perform from lock_receipt(new.receipt_id);
        select r.customer_id, r.series_id, r.date, exists (
                select from receipt_cancellations c where c.company_id = r.company_id and c.receipt_id = r.id
            ) into customer, series, new.document_date, is_cancelled
            from receipts r where r.company_id = new.company_id and r.id = new.receipt_id;
        new.is_original := not is_receipt_printed(new.receipt_id);
    end if;
    if is_cancelled then
        raise exception 'it was cancelled' using errcode = 'restrict_violation', constraint = 'email_changed';
    end if;
    if is_document_being_sent(new.document_id) or is_receipt_being_sent(new.receipt_id) then
        raise exception 'someone is sending it' using errcode = 'restrict_violation', constraint = 'email_changed';
    end if;
    select * into last from customer_emails e
        where e.company_id = new.company_id and e.customer_id = customer
        order by e.revision desc limit 1;
    if new.customer_id is distinct from customer or new.revision is distinct from last.revision
        or last.email is null or last.answer not in ('word', 'writing', 'contract')
        or last.restoration < last_restoration()
    then
        raise exception 'the customer didn''t accept it like this'
            using errcode = 'restrict_violation', constraint = 'email_changed';
    end if;
    -- A series that isn't there is for training, as all of them are for now.
    new.is_test := coalesce((
        select s.training from series s where s.company_id = new.company_id and s.id = series
    ), true);
    if new.is_test then
        select c.email into expected from companies c
            where c.id = new.company_id and not company_email_is_from_a_copy();
    else
        expected := last.email;
    end if;
    if new.email is distinct from expected or expected is null then
        raise exception 'it can''t go to this address'
            using errcode = 'restrict_violation', constraint = 'email_changed';
    end if;
    new.user_code := session_code();
    new.at := clock_timestamp();
    new.outcome := null;
    new.because := null;
    new.detail := null;
    new.mistake_by := null;
    new.mistake_at := null;
    new.erased_by := null;
    new.erased_at := null;
    return new;
end $$;
create trigger follows_the_rules before insert on sent_emails
    for each row execute function follow_the_rules_of_an_email();

-- One step at a time, and none of them back. Whoever reaches the table can't change anything else either.
create function only_the_next_step() returns trigger
    language plpgsql set search_path = public, pg_temp as $$
declare
    answer constant text[] := array['outcome', 'because', 'detail'];
    mistake constant text[] := array['mistake_by', 'mistake_at'];
    address constant text[] := array['email', 'erased_by', 'erased_at'];
begin
    if new.outcome is not null and to_jsonb(new) - answer = to_jsonb(old) - answer
        -- Someone may have read that nobody knows, and sent a second copy. It stays like that.
        and waits_for_an_answer(old.outcome, old.at)
    then
        return new;
    end if;
    if old.mistake_at is null and new.mistake_at is not null
        and to_jsonb(new) - mistake = to_jsonb(old) - mistake
    then
        return new;
    end if;
    if old.email is not null and new.email is null and (old.mistake_at is not null or is_address_due(old))
        and to_jsonb(new) - address = to_jsonb(old) - address
    then
        return new;
    end if;
    raise exception 'what was sent doesn''t change' using errcode = 'restrict_violation';
end $$;
create trigger only_takes_the_next_step before update on sent_emails
    for each row execute function only_the_next_step();

-- Until it's known, nobody can say whether the customer has the original.
create function refuse_while_being_sent() returns trigger
    language plpgsql set search_path = public, pg_temp as $$
declare
    is_being_sent boolean;
begin
    if tg_table_name = 'cancellations' then
        perform from documents where company_id = new.company_id and id = new.document_id for no key update;
        is_being_sent := is_document_being_sent(new.document_id);
    else
        perform from receipts where company_id = new.company_id and id = new.receipt_id for no key update;
        is_being_sent := is_receipt_being_sent(new.receipt_id);
    end if;
    if is_being_sent then
        raise exception 'it''s being sent by email' using errcode = 'restrict_violation', constraint = 'being_sent';
    end if;
    return new;
end $$;
create trigger waits_for_the_email before insert on cancellations
    for each row execute function refuse_while_being_sent();
create trigger waits_for_the_email before insert on receipt_cancellations
    for each row execute function refuse_while_being_sent();

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

create function mark_email_mistake(p_id uuid) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
begin
    perform current_admin();
    update sent_emails set mistake_by = (current_session()).code, mistake_at = clock_timestamp()
        where company_id = current_company() and id = p_id and mistake_at is null;
    if found then
        perform log_admin('marked an email as a mistake', jsonb_build_object('email_id', p_id));
    end if;
end $$;

-- Only the address. What was sent, when, by whom, and who said that it was a mistake stay.
create function erase_sent_address(p_id uuid, p_before_the_day boolean) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    sent sent_emails;
begin
    perform current_admin();
    select * into sent from sent_emails where company_id = current_company() and id = p_id;
    if not found or sent.email is null then
        return;
    end if;
    if not is_address_due(sent) then
        if sent.mistake_at is null then
            raise exception 'nobody said that it was a mistake'
                using errcode = 'check_violation', constraint = 'not_a_mistake';
        end if;
        if not coalesce(p_before_the_day, false) then
            raise exception 'it''s too soon to erase it'
                using errcode = 'check_violation', constraint = 'too_soon_to_erase';
        end if;
    end if;
    update sent_emails
        set email = null, erased_by = (current_session()).code, erased_at = clock_timestamp()
        where company_id = current_company() and id = p_id;
    perform log_admin('erased the address of an email', jsonb_build_object('email_id', p_id));
end $$;
revoke execute on function mark_email_mistake, erase_sent_address from public;
grant execute on function mark_email_mistake, erase_sent_address to open_fatura_app;

-- As in `0040_sheets.sql`, with this table.
create or replace function rows_of_other_companies() returns table (table_name text, how_many bigint)
    language sql stable security definer set search_path = public, pg_temp as $$
    select name, count(*) from (
        select 'series' as name, company_id from series
        union all select 'documents', company_id from documents
        union all select 'document_lines', company_id from document_lines
        union all select 'document_payments', company_id from document_payments
        union all select 'document_withholdings', company_id from document_withholdings
        union all select 'document_sheets', company_id from document_sheets
        union all select 'cancellations', company_id from cancellations
        union all select 'customer_emails', company_id from customer_emails
        union all select 'receipts', company_id from receipts
        union all select 'receipt_lines', company_id from receipt_lines
        union all select 'receipt_payments', company_id from receipt_payments
        union all select 'receipt_withholdings', company_id from receipt_withholdings
        union all select 'receipt_sheets', company_id from receipt_sheets
        union all select 'series_before_sheets', company_id from series_before_sheets
        union all select 'receipt_cancellations', company_id from receipt_cancellations
        union all select 'audit_log', company_id from audit_log
        union all select 'integrity_failures', company_id from integrity_failures
        union all select 'sent_emails', company_id from sent_emails
        union all select 'restorations', company_id from restorations
    ) as everything
    where not exists (select from companies c where c.id = everything.company_id)
    group by name order by name
$$;

reset role;
revoke create on schema public from open_fatura_access;
