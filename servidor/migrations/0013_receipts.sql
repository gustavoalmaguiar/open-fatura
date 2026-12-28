-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Receipts (`RG` in SAF-T): what was received for invoices and debit notes, and what the customer
-- withheld. They aren't signed (Despacho n.º 8632/2014, 1.1), so what finds a change is the hash of their
-- content, here and in the log.

alter table series
    drop constraint series_kind_check,
    add constraint series_kind_check check (kind in ('FT', 'FS', 'FR', 'ND', 'NC', 'RG')),
    -- Those receipts are `RC`, and separate the VAT (Decreto-Lei n.º 71/2013, annex, article 6(3)).
    add constraint receipts_outside_cash_vat check (kind <> 'RG' or not cash_vat);
-- The number of a document comes from its series.
alter table documents
    add constraint documents_are_not_receipts check (document_number !~ '^RG ');

-- The same columns as in `documents`, for the same reasons.
create table receipts (
    company_id uuid not null,
    -- Whoever asks for it chooses it, so that asking twice doesn't give two receipts.
    id uuid not null,
    series_id uuid not null,
    number bigint not null check (number > 0),
    document_number text not null check (document_number ~ '^RG '),
    atcud text not null,
    date date not null check (date between '2000-01-01' and '9999-12-31'),
    system_entry_date timestamp not null,
    saved_at timestamptz not null,
    user_code text not null,
    issuer_nif text not null,
    issuer_name text not null,
    issuer_address text not null,
    issuer_city text not null,
    issuer_postal_code text not null,
    -- Null for a final consumer.
    customer_id uuid,
    customer_code text not null,
    customer_nif text not null,
    customer_name text not null,
    customer_address text not null,
    customer_city text not null,
    customer_postal_code text not null,
    customer_country text not null,
    -- Whether it says that there was no withholding (Código do IRS, article 101-B(2)).
    waives_withholding boolean not null,
    -- With what was withheld (Portaria n.º 302/2016, annex I, 4.4.4.15.3).
    total numeric not null check (total > 0 and total < 'infinity' and scale(total) = 2),
    content_hash bytea not null check (length(content_hash) = 32),
    primary key (company_id, id),
    unique (company_id, series_id, number),
    foreign key (company_id, series_id) references series
);

create table receipt_lines (
    company_id uuid not null,
    receipt_id uuid not null,
    line_number smallint not null check (line_number > 0),
    document_id uuid not null,
    document_number text not null,
    document_date date not null,
    amount numeric not null check (amount > 0 and amount < 'infinity' and scale(amount) = 2),
    primary key (company_id, receipt_id, line_number),
    unique (company_id, receipt_id, document_id),
    foreign key (company_id, receipt_id) references receipts,
    foreign key (company_id, document_id) references documents
);
create index receipt_lines_document on receipt_lines (company_id, document_id);

create table receipt_payments (
    company_id uuid not null,
    receipt_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `PaymentMechanism` in SAF-T (4.4.4.10.1).
    mechanism text not null check (mechanism in (
        'CC', 'CD', 'CH', 'CI', 'CO', 'CS', 'DE', 'LC', 'MB', 'NU', 'OU', 'PR', 'TB', 'TR'
    )),
    amount numeric not null check (amount > 0 and amount < 'infinity' and scale(amount) = 2),
    date date not null check (date between '2000-01-01' and '9999-12-31'),
    primary key (company_id, receipt_id, line_number),
    foreign key (company_id, receipt_id) references receipts
);

create table receipt_withholdings (
    company_id uuid not null,
    receipt_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `WithholdingTaxType` in SAF-T (4.4.4.16.1).
    kind text not null check (kind in ('IRS', 'IRC', 'IS')),
    description text not null check (length(description) <= 60 and description ~ '[^[:space:]]'),
    amount numeric not null check (amount > 0 and amount < 'infinity' and scale(amount) = 2),
    primary key (company_id, receipt_id, line_number),
    foreign key (company_id, receipt_id) references receipts
);

-- A receipt with a row here is cancelled, as in `cancellations`.
create table receipt_cancellations (
    company_id uuid not null,
    receipt_id uuid not null,
    user_code text not null,
    system_entry_date timestamp not null,
    saved_at timestamptz not null,
    -- `Reason` in SAF-T (4.4.4.9.3).
    reason text not null check (length(reason) between 1 and 50 and reason ~ '[^[:space:]]'),
    content_hash bytea not null check (length(content_hash) = 32),
    primary key (company_id, receipt_id),
    foreign key (company_id, receipt_id) references receipts
);

-- The same rules as in the other tables of a company with what never changes.
do $$
declare
    name text;
begin
    foreach name in array array[
        'receipts', 'receipt_lines', 'receipt_payments', 'receipt_withholdings',
        'receipt_cancellations'
    ] loop
        execute format('alter table %I enable row level security', name);
        execute format('alter table %I force row level security', name);
        execute format(
            'create policy same_company on %I using (company_id = current_company())', name
        );
        execute format(
            'create policy needs_a_session on %I as restrictive to open_fatura_app
             using ((select session_code()) is not null)', name
        );
        execute format(
            'create policy readers_dont_add on %I as restrictive for insert to open_fatura_app
             with check ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_change on %I as restrictive for update to open_fatura_app
             using ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_delete on %I as restrictive for delete to open_fatura_app
             using ((select may_write()))', name
        );
        execute format(
            'create trigger never_changes before update or delete on %I
             for each row execute function refuse_change()', name
        );
        execute format(
            'create trigger never_emptied before truncate on %I
             for each statement execute function refuse_change()', name
        );
        execute format('grant select on %I to open_fatura_app, open_fatura_checks', name);
    end loop;
end $$;

create trigger only_a_person before insert on receipts
    for each row execute function only_a_person();
create trigger only_a_person before insert on receipt_cancellations
    for each row execute function only_a_person();
create trigger takes_next_number before insert on receipts
    for each row execute function take_next_number();

create function refuse_later_receipt_lines() returns trigger language plpgsql as $$
begin
    if exists (
        select from added
        where not exists (
            select from receipts
            where company_id = current_company()
                and id = added.receipt_id
                and xmin = pg_current_xact_id()::xid
        )
        -- The lines come last, and only they check that everything adds up.
        or exists (
            select from receipt_lines l
            where l.company_id = current_company() and l.receipt_id = added.receipt_id
        )
    ) then
        raise exception 'issued receipts don''t take new lines'
            using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create trigger only_with_the_receipt after insert on receipt_payments
    referencing new table as added
    for each statement execute function refuse_later_receipt_lines();
create trigger only_with_the_receipt after insert on receipt_withholdings
    referencing new table as added
    for each statement execute function refuse_later_receipt_lines();

-- The receipts of a document that still count.
create function active_receipt_lines(p_document uuid) returns setof receipt_lines
    language sql stable as $$
    select l.* from receipt_lines l
    where l.company_id = current_company() and l.document_id = p_document and not exists (
        select from receipt_cancellations c
        where c.company_id = current_company() and c.receipt_id = l.receipt_id
    )
$$;

-- The invoice that a note corrects, or the document itself.
create function invoice_of(p_document uuid) returns uuid language sql stable
    return coalesce((
        select l.corrects_document_id from document_lines l
        where l.company_id = current_company() and l.document_id = p_document
            and l.corrects_document_id is not null
        limit 1
    ), p_document);

-- An invoice and the debit notes that corrected its VAT. A credit note only names the invoice, and also takes
-- back the VAT that they added, so what is outstanding in each one depends on the others. Everything else is
-- by itself, and so is what was cancelled.
--
-- The number of rows is for the planner. Without it, Postgres thinks that there are a thousand, and reads
-- whole tables of the company.
create function settled_together(p_document uuid) returns setof documents
    language plpgsql stable rows 2 as $$
declare
    -- One thing at a time, or Postgres would read every document of the company.
    root uuid := p_document;
begin
    if exists (
        select from document_lines l
            join documents d on d.company_id = current_company() and d.id = l.document_id
        where l.company_id = current_company() and l.document_id = p_document
            and l.charged_vat_percent is not null and not is_credit_note(d.document_number)
    ) and not exists (
        select from cancellations c
        where c.company_id = current_company() and c.document_id = p_document
    ) then
        root := invoice_of(p_document);
    end if;
    return query select d.* from documents d
        where d.company_id = current_company() and d.id = root;
    return query select n.* from active_notes(root) n
        where not is_credit_note(n.document_number) and exists (
            select from document_lines l
            where l.company_id = current_company() and l.document_id = n.id
                and l.charged_vat_percent is not null
        );
end $$;

-- What was already credited and settled of an invoice or a debit note, what is outstanding and what there is
-- to give back. No rows if there is no such document.
--
-- The law doesn't say which document a credit note is for when the VAT of its invoice was corrected, so this
-- is our choice. A credit note can't be for a correction that came later. For the others, it first takes what
-- is still outstanding in the corrections, from the last one, and then in the invoice, so what is outstanding
-- in the end is first of the invoice. The rest is to give back, and is of the invoice.
--
-- The order comes from what each correction says that it came after, and not from the clock. Nothing keeps
-- what was given back, so a correction is owed by itself, whatever there was to give back before it.
--
-- It doesn't look at whether the document was cancelled, or at its kind. Nobody pays a cancelled one or a
-- credit note, so whoever shows this has to leave them out. `p_except` is a receipt that doesn't count.
create function document_balance(
    p_document uuid,
    p_except uuid default null,
    out total numeric,
    out credited numeric,
    out settled numeric,
    out outstanding numeric,
    out to_return numeric
) returns setof record language plpgsql stable rows 1 as $$
declare
    -- The invoice first, and then the corrections, from the first one on.
    parts uuid[];
    unpaid numeric[];
    place integer;
    note record;
    part numeric;
    rest numeric;
    left_over numeric := 0.00;
begin
    select array_agg(p.id order by p.came_after, p.id), array_agg(p.unpaid order by p.came_after, p.id),
            max(p.gross) filter (where p.id = p_document),
            max(p.settled) filter (where p.id = p_document)
        into parts, unpaid, total, settled
        from (
            select d.id, d.gross, r.settled, d.gross - r.settled as unpaid, case
                when d.document_number ~ '^FT ' then -1
                -- Only the other corrections. The list also has notes that were cancelled afterwards.
                else (
                    select count(distinct o.id)
                    from document_lines l
                        join settled_together(p_document) o
                            on o.document_number = any(l.corrects_after)
                    where l.company_id = current_company() and l.document_id = d.id
                )
            end as came_after
            from settled_together(p_document) d, lateral (
                select coalesce(sum(l.amount), 0.00) as settled from active_receipt_lines(d.id) l
                where l.receipt_id is distinct from p_except
            ) r
        ) p;
    if parts is null then
        return;
    end if;
    place := array_position(parts, p_document);
    -- In any order. Each one takes first from the last correction that it can be for, so what is left in the
    -- end is always the same.
    for note in
        select n.gross, c.can_be_for from active_notes(parts[1]) n, lateral (
            select array(
                select not exists (
                    select from document_lines l
                    where l.company_id = current_company() and l.document_id = p.id
                        and n.document_number = any(l.corrects_after)
                )
                from unnest(parts) with ordinality as p(id, place)
                order by p.place
            ) as can_be_for
        ) c
        where is_credit_note(n.document_number)
    loop
        rest := note.gross;
        for p in reverse cardinality(parts)..1 loop
            if note.can_be_for[p] then
                part := least(rest, unpaid[p]);
                unpaid[p] := unpaid[p] - part;
                rest := rest - part;
            end if;
        end loop;
        left_over := left_over + rest;
    end loop;
    outstanding := unpaid[place];
    to_return := case when place = 1 then left_over else 0.00 end;
    credited := total - settled - outstanding + to_return;
    return next;
end $$;

-- Whoever corrects or cancels one of these documents waits, and so does whoever receives from it. What is
-- left of a debit note also depends on its invoice. Cancelling a debit note locks the invoice first, so the
-- invoices come first here too.
create function hold_settled(p_documents uuid[]) returns void language plpgsql as $$
begin
    -- The list first. With an `or`, Postgres would read every document of the company.
    perform hold_document(d.id) from (
        select d.id from documents d
        where d.company_id = current_company() and d.id = any(array(
            select unnest(p_documents)
            union
            select l.corrects_document_id from document_lines l
            where l.company_id = current_company() and l.document_id = any(p_documents)
        ))
        order by d.document_number !~ '^FT ', d.id
    ) d;
end $$;

-- The application checks all of this before, and says what is wrong. This is for whatever saves a receipt
-- in another way. The lines come after the payments and the withholdings, and close the receipt.
create function check_receipt_lines() returns trigger language plpgsql as $$
declare
    receipt receipts;
begin
    if exists (
        select from added
        where not exists (
            select from receipts
            where company_id = current_company()
                and id = added.receipt_id
                and xmin = pg_current_xact_id()::xid
        )
    ) then
        raise exception 'issued receipts don''t take new lines'
            using errcode = 'restrict_violation';
    end if;
    perform hold_settled(array(select document_id from added));
    for receipt in
        select * from receipts r
        where r.company_id = current_company() and r.id in (select receipt_id from added)
    loop
        if receipt.total <> (
            select sum(l.amount) from receipt_lines l
            where l.company_id = current_company() and l.receipt_id = receipt.id
        ) or receipt.total <> (
            select coalesce(sum(p.amount), 0) from receipt_payments p
            where p.company_id = current_company() and p.receipt_id = receipt.id
        ) + (
            select coalesce(sum(w.amount), 0) from receipt_withholdings w
            where w.company_id = current_company() and w.receipt_id = receipt.id
        ) then
            raise exception 'the receipt doesn''t add up' using errcode = 'restrict_violation';
        end if;
        if exists (
            select from receipt_payments p
            where p.company_id = current_company() and p.receipt_id = receipt.id
                -- Nor one that hasn't happened yet, in a receipt with a date in the future.
                and p.date > least(receipt.date, receipt.system_entry_date::date)
        ) then
            raise exception 'the receipt is older than a payment'
                using errcode = 'restrict_violation';
        end if;
        if receipt.customer_id is null and 1 < (
            select count(*) from receipt_lines l
            where l.company_id = current_company() and l.receipt_id = receipt.id
        ) then
            raise exception 'nobody knows if two final consumers are the same'
                using errcode = 'restrict_violation';
        end if;
        if exists (
            select from receipt_lines l
                left join documents d on d.company_id = current_company() and d.id = l.document_id
            where l.company_id = current_company() and l.receipt_id = receipt.id and (
                d.id is null
                or split_part(d.document_number, ' ', 1) not in ('FT', 'ND')
                or d.cash_vat
                or d.customer_id is distinct from receipt.customer_id
                or d.date > receipt.date
                or (d.document_number, d.date) <> (l.document_number, l.document_date)
                or exists (
                    select from cancellations c
                    where c.company_id = current_company() and c.document_id = d.id
                )
            )
        ) then
            raise exception 'a document can''t be in this receipt'
                using errcode = 'restrict_violation';
        end if;
        if exists (
            select from receipt_lines l, document_balance(l.document_id, receipt.id) b
            where l.company_id = current_company() and l.receipt_id = receipt.id
                and l.amount > b.outstanding
        ) then
            raise exception 'the receipt has more than what is outstanding'
                using errcode = 'restrict_violation';
        end if;
    end loop;
    return null;
end $$;
create trigger settles_what_it_can after insert on receipt_lines
    referencing new table as added
    for each statement execute function check_receipt_lines();

create function check_receipt_cancellation() returns trigger language plpgsql as $$
begin
    -- Decreto-Lei n.º 28/2019, article 11(2)(c).
    if exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    ) then
        raise exception 'the company is stopped' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger only_when_intact before insert on receipt_cancellations
    for each row execute function check_receipt_cancellation();

-- The same as before, and also not while there are receipts. It's our choice (docs/duvidas-at.md, 5.12).
create or replace function check_cancellation() returns trigger language plpgsql as $$
begin
    -- Decreto-Lei n.º 28/2019, article 11(2)(c).
    if exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    ) then
        raise exception 'the company is stopped' using errcode = 'restrict_violation';
    end if;
    perform hold_document(new.document_id);
    if exists (select from active_notes(new.document_id)) then
        raise exception 'the document has notes that still count'
            using errcode = 'restrict_violation';
    end if;
    if has_later_notes(new.document_id) then
        raise exception 'there are later notes that depend on this one'
            using errcode = 'restrict_violation';
    end if;
    if exists (select from active_receipt_lines(new.document_id)) then
        raise exception 'the document has receipts that still count'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;

-- When the last receipt of a document was issued or cancelled. Otherwise it could look like it was cancelled
-- before the receipts that had to go first. It isn't in `last_saved_at`, because someone who is correcting an
-- invoice would have to see it again whenever a receipt comes in.
create function last_settled_at(p_document uuid) returns bigint language sql stable
    return (
        select epoch(greatest(max(r.saved_at), max(c.saved_at)))
        from receipts r
            left join receipt_cancellations c
                on c.company_id = current_company() and c.receipt_id = r.id
        where r.company_id = current_company() and r.id in (
            select l.receipt_id from receipt_lines l
            where l.company_id = current_company() and l.document_id = p_document
        )
    );

-- A receipt as `Receipt` reads it in the application.
create function receipt_json(r receipts) returns jsonb language sql stable
    return to_jsonb(r) || jsonb_build_object(
        'saved_at', epoch(r.saved_at),
        'total', r.total::text,
        'content_hash', encode(r.content_hash, 'hex'),
        'lines', (
            select coalesce(jsonb_agg(
                to_jsonb(l) || jsonb_build_object('amount', l.amount::text) order by l.line_number
            ), '[]')
            from receipt_lines l
            where l.company_id = current_company() and l.receipt_id = r.id
        ),
        'payments', (
            select coalesce(jsonb_agg(
                to_jsonb(p) || jsonb_build_object('amount', p.amount::text) order by p.line_number
            ), '[]')
            from receipt_payments p
            where p.company_id = current_company() and p.receipt_id = r.id
        ),
        'withholdings', (
            select coalesce(jsonb_agg(
                to_jsonb(w) || jsonb_build_object('amount', w.amount::text) order by w.line_number
            ), '[]')
            from receipt_withholdings w
            where w.company_id = current_company() and w.receipt_id = r.id
        )
    );

-- Each receipt is in the log once, with its hash, and so is each cancellation. `document_id` is the
-- receipt.
create unique index audit_log_receipts on audit_log (company_id, document_id)
    where action = 'issued a receipt';
create unique index audit_log_receipt_cancellations on audit_log (company_id, document_id)
    where action = 'cancelled a receipt';

-- A receipt with its cancellation, and what the log has for both, as `logged_cancellation` does.
create function issued_receipt_json(p_receipt uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'receipt', receipt_json(r),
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

-- The only way in which the application can create a receipt. As in `issue_document`, the triggers check
-- the number and what it settles.
create function issue_receipt(p_receipt jsonb) returns void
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
end $$;

-- As `lock_document`, for whoever cancels a receipt.
create function lock_receipt(
    p_receipt uuid,
    out user_code text,
    out is_admin boolean,
    out stopped boolean,
    out now bigint,
    out local_time text,
    out company_saved_at bigint,
    out issued jsonb
) language plpgsql security definer set search_path = public, pg_temp as $$
declare
    moment timestamptz;
begin
    perform session_code();
    perform from receipts where company_id = current_company() and id = p_receipt
        for no key update;
    -- Again, because they may have left the company while this waited.
    select s.code, s.role = 'admin' into user_code, is_admin from current_session() s;
    stopped := exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    );
    select epoch(max(s.last_saved_at))
        into company_saved_at from series s where s.company_id = current_company();
    moment := date_trunc('second', clock_timestamp());
    now := extract(epoch from moment)::bigint;
    select to_char(moment at time zone c.time_zone, 'YYYY-MM-DD"T"HH24:MI:SS')
        into local_time from companies c where c.id = current_company();
    issued := issued_receipt_json(p_receipt);
end $$;

-- The only way in which the application can cancel a receipt.
create function cancel_receipt(p_cancellation jsonb) returns void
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
            'content_hash', encode(cancellation.content_hash, 'hex'),
            'confirmed', 'the customer doesn''t have the original'
        ));
end $$;

revoke execute on function issue_receipt, lock_receipt, cancel_receipt from public;
grant execute on function issue_receipt, lock_receipt, cancel_receipt to open_fatura_app;

-- The application can also log this one.
drop policy only_functions_log_the_rest on audit_log;
do $$
begin
    execute format(
        'create policy only_functions_log_the_rest on audit_log as restrictive for insert
         with check (current_user in (%L, ''open_fatura_access'') or action in (
             ''confirmed a date in the future'', ''confirmed a clock that is behind'',
             ''confirmed that the price had no VAT'', ''exported SAF-T'', ''printed the original'',
             ''confirmed a repeated receipt''
         ))', current_user
    );
end $$;
