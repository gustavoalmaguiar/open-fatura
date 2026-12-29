-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Documents that were issued after the last backup, and of which only the duplicate was left. They come back as new
-- documents, in series only for them, and say which one each of them was (Despacho n.º 8632/2014, 2.5).

-- What the series recovers, and of which year. The law only says that it's "específica anual" (2.5.2). Our reading: the
-- year is the one of the dates of the originals. What comes from paper has rules of its own (2.4), and will have another name here.
alter table series
    add column recovers text check (recovers = 'duplicates'),
    add column recovers_year smallint check (recovers_year between 2000 and 2999),
    add constraint recovers_a_year check ((recovers is null) = (recovers_year is null));

-- The number and the ATCUD of the original, as they are in the duplicate. The documents that were never lost have
-- nothing here, and neither does their hash.
alter table documents
    add column recovers_number text
        check (length(recovers_number) between 6 and 60 and recovers_number ~ '^[^ ]+ [^ /^]+/[1-9][0-9]*$'),
    add column recovers_atcud text
        check (length(recovers_atcud) <= 100 and recovers_atcud ~ '^[A-Za-z0-9]{8,50}-[1-9][0-9]*$'),
    add constraint recovers_one_document check (
        (recovers_number is null) = (recovers_atcud is null)
        and split_part(recovers_number, '/', 2) = split_part(recovers_atcud, '-', 2)
        and split_part(recovers_number, ' ', 1) = split_part(document_number, ' ', 1)
    );
-- To find who recovered one. Upper and lower case are the same series for the AT.
create index recovered_documents on documents (company_id, lower(recovers_number))
    where recovers_number is not null;

-- As in `0001_tables.sql`, and what it recovers never changes either.
create or replace function check_series_change() returns trigger language plpgsql as $$
begin
    if (new.company_id, new.id, new.kind, new.code, new.validation_code, new.training, new.recovers,
            new.recovers_year)
        is distinct from
        (old.company_id, old.id, old.kind, old.code, old.validation_code, old.training, old.recovers,
            old.recovers_year)
    then
        raise exception 'the identity of a series never changes'
            using errcode = 'restrict_violation';
    end if;
    -- 1.6: numbers are continuous.
    if new.last_number not in (old.last_number, old.last_number + 1) then
        raise exception 'the numbers of a series have no gaps' using errcode = 'restrict_violation';
    end if;
    -- 1.9: a series that was closed isn't used again.
    if old.closed_at is not null then
        raise exception 'the series is closed' using errcode = 'restrict_violation';
    end if;
    -- Their dates can go back (2.5.6), so only this says in which order they were recovered. Our reading.
    if new.recovers is not null and new.last_saved_at < old.last_saved_at then
        raise exception 'the clock is behind the last document of the series'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;

-- The recovered documents that count.
create function recovered_already() returns setof documents language sql stable as $$
    select d.* from documents d
    where d.company_id = current_company() and d.recovers_number is not null and not exists (
        select from cancellations c where c.company_id = current_company() and c.document_id = d.id
    )
$$;

-- Whoever recovers a document, or creates a series, waits for the others: one of them could be using the number that the
-- other one looks for. Whoever asks something after this sees what they did.
create function lock_recovered(p_company uuid) returns void language sql as $$
    select pg_advisory_xact_lock(hashtextextended('recovered documents ' || p_company::text, 0))
$$;

-- Whether a document can take the place of the one that it says. The application compares it with the duplicate, and
-- this only knows what is in the database.
create function check_recovered() returns trigger language plpgsql as $$
declare
    of_series series;
    original series;
    of_name text := split_part(new.recovers_number, '/', 1);
    of_number text := split_part(new.recovers_number, '/', 2);
    of_code text := split_part(new.recovers_atcud, '-', 1);
begin
    select * into of_series from series where company_id = current_company() and id = new.series_id;
    if (new.recovers_number is null) <> (of_series.recovers is null) then
        raise exception 'recovered documents have series only for them'
            using errcode = 'restrict_violation', constraint = 'recovered_in_its_series';
    end if;
    if new.recovers_number is null then
        return null;
    end if;
    if not exists (
        select from memberships m
        where m.company_id = current_company() and m.code = new.user_code and m.role = 'admin'
            and m.removed_at is null
    ) then
        raise exception 'only an administrator can recover a document'
            using errcode = 'restrict_violation', constraint = 'recovered_by_an_administrator';
    end if;
    if extract(year from new.date) <> of_series.recovers_year then
        raise exception 'the series recovers documents of another year'
            using errcode = 'restrict_violation', constraint = 'recovered_in_its_year';
    end if;
    if not exists (select from restorations where company_id = current_company()) then
        raise exception 'nothing was lost, because no copy was put back'
            using errcode = 'restrict_violation', constraint = 'recovered_after_a_copy';
    end if;
    perform lock_recovered(new.company_id);
    -- If the copy knows the series, it only lost what came after its last number, and only if it was closed when the copy
    -- was put back. Any other series goes on, and will use that number.
    select * into original from series s
        where s.company_id = current_company()
            and (lower(s.kind || ' ' || s.code) = lower(of_name) or lower(s.validation_code) = lower(of_code))
        order by lower(s.kind || ' ' || s.code) = lower(of_name) desc limit 1;
    if found and (
        original.recovers is not null or of_number::numeric <= original.last_number
        or original.kind || ' ' || original.code <> of_name
        or original.validation_code <> of_code
        or original.cash_vat <> new.cash_vat
        or not exists (
            select from restorations r
            where r.company_id = current_company() and r.series @> jsonb_build_array(
                jsonb_build_object('kind', original.kind, 'code', original.code)
            )
        )
    ) then
        raise exception 'the original isn''t one that the copy lost'
            using errcode = 'restrict_violation', constraint = 'recovered_was_lost';
    end if;
    -- Only one that counts for each original (3.2.2). A series only has one code for the ATCUD, and the other way around,
    -- so whoever writes one of the two wrong doesn't recover the same document again.
    if exists (
        select from recovered_already() d
        where d.id <> new.id and (
            lower(d.recovers_number) = lower(new.recovers_number)
            or lower(d.recovers_atcud) = lower(new.recovers_atcud)
        )
    ) then
        raise exception 'the original was already recovered'
            using errcode = 'restrict_violation', constraint = 'recovered_once';
    end if;
    if exists (
        select from recovered_already() d
        where d.id <> new.id
            and (split_part(d.recovers_number, '/', 1) = of_name)
                <> (split_part(d.recovers_atcud, '-', 1) = of_code)
    ) then
        raise exception 'another recovered document says something else of that series'
            using errcode = 'restrict_violation', constraint = 'recovered_series_has_one_code';
    end if;
    return null;
end $$;
create trigger recovers_what_was_lost after insert on documents
    for each row execute function check_recovered();

-- The series of a recovered document can't come back, or it would issue the same numbers again. A cancelled one counts
-- too: SAF-T still has the number of its original.
create function check_new_series() returns trigger language plpgsql as $$
begin
    perform lock_recovered(new.company_id);
    if exists (
        select from documents d
        where d.company_id = new.company_id and d.recovers_number is not null
            and lower(split_part(d.recovers_number, '/', 1)) = lower(new.kind || ' ' || new.code)
    ) then
        raise exception 'a recovered document is of a series with this code'
            using errcode = 'restrict_violation', constraint = 'series_was_lost';
    end if;
    if exists (
        select from documents d
        where d.company_id = new.company_id and d.recovers_number is not null
            and lower(split_part(d.recovers_atcud, '-', 1)) = lower(new.validation_code)
    ) then
        raise exception 'a recovered document has this validation code'
            using errcode = 'restrict_violation', constraint = 'validation_code_was_lost';
    end if;
    return null;
end $$;
create trigger never_one_that_was_lost after insert on series
    for each row execute function check_new_series();

-- As in `0002_issue.sql`, and what the series recovers.
drop function lock_series(uuid, uuid);
create function lock_series(
    p_series uuid,
    p_user uuid,
    out user_code text,
    out kind text,
    out code text,
    out validation_code text,
    out last_number bigint,
    out closed boolean,
    out stopped boolean,
    out now bigint,
    out local_time text,
    out company_saved_at bigint,
    out last_document jsonb,
    out signature_before_last text,
    out recovers_year smallint
) language plpgsql as $$
declare
    moment timestamptz;
begin
    select s.kind, s.code, s.validation_code, s.last_number, s.closed_at is not null, s.recovers_year
        into kind, code, validation_code, last_number, closed, recovers_year
        from series s
        where s.company_id = current_company() and s.id = p_series
        -- Others can still write drafts for the series.
        for no key update;
    if not found then
        return;
    end if;
    -- The user may have left the company in the meantime.
    user_code := active_code(p_user);
    -- Before the clock, or a document saved in between would seem to come from the future.
    select extract(epoch from max(s.last_saved_at))::bigint
        into company_saved_at from series s where s.company_id = current_company();
    -- Only after the lock. `now()` is the time in which the transaction started, which can be
    -- before the previous document was saved.
    moment := date_trunc('second', clock_timestamp());
    now := extract(epoch from moment)::bigint;
    select to_char(moment at time zone c.time_zone, 'YYYY-MM-DD"T"HH24:MI:SS')
        into local_time from companies c where c.id = current_company();
    stopped := exists (
        select from integrity_failures f
        where f.company_id = current_company() and f.closed_at is null
    );
    select document_json(d) into last_document
        from documents d
        where d.company_id = current_company() and d.series_id = p_series
        order by d.number desc limit 1;
    select d.signature into signature_before_last
        from documents d
        where d.company_id = current_company() and d.series_id = p_series
        order by d.number desc offset 1 limit 1;
end $$;

-- As in `0026_restored_copies.sql`, and what someone says of a duplicate.
create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt', 'confirmed a draft from a copy',
        'confirmed the totals of a duplicate', 'confirmed a series that the copy doesn''t know'
    );

-- As in `0024_cancelled_original.sql`. Nothing here printed a recovered document, but the customer has the duplicate.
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
            exists (
                select from audit_log
                where company_id = company and document_id = cancellation.document_id
                    and action = 'printed the original'
            ),
            coalesce((p_cancellation ->> 'original_is_back')::boolean, false)
        ) || coalesce((
            select jsonb_build_object('original', 'the customer has ' || d.recovers_number)
            from documents d
            where d.company_id = company and d.id = cancellation.document_id and d.recovers_number is not null
                and not coalesce((p_cancellation ->> 'original_is_back')::boolean, false)
        ), '{}'));
end $$;

-- As in `0030_replace.sql`, but `saved_at` of a recovered invoice is the start of the day that it has.
create or replace function replaced_by_this(p_invoice uuid)
    returns table (invoice uuid, undone uuid[], saved_at timestamptz) language sql stable as $$
    with recursive before as (
        select d.replaces_document_id as invoice, d.replaces_undone_notes || d.replaces_note_id as undone
        from documents d
        where d.company_id = current_company() and d.id = p_invoice and d.replaces_document_id is not null
        union all
        select d.replaces_document_id, d.replaces_undone_notes || d.replaces_note_id
        from before b join documents d on d.company_id = current_company() and d.id = b.invoice
        where d.replaces_document_id is not null
    )
    select b.invoice, b.undone, case
            when d.recovers_number is null then d.saved_at
            else least(d.saved_at, d.date::timestamp at time zone (
                select c.time_zone from companies c where c.id = current_company()
            ))
        end
    from before b join documents d on d.company_id = current_company() and d.id = b.invoice
$$;

-- As in `0030_replace.sql`. A recovered invoice was sold on its date, and not when someone found the duplicate. If not, an
-- old price would hide what changed since then.
create or replace function last_sale(
    p_product uuid, p_customer uuid, p_with_price boolean, p_customer_reasons text[]
) returns table (
    document_id uuid, document_number text, document_date date, saved_at timestamptz,
    vat_since timestamptz, quantity numeric,
    unit text, unit_price numeric, discount_percent numeric, tax_region text, vat_category text,
    vat_percent numeric, exemption_code text
) language sql stable as $$
    select d.id, d.document_number, d.date, d.sold_at,
        greatest(d.sold_at, (
            select max(n.saved_at) from active_notes(d.id) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where c.corrects_line = l.line_number and c.charged_vat_percent is not null
        ), (
            select max(n.saved_at) from replaced_by_this(d.id) b
                cross join lateral active_notes(b.invoice) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where c.product_id = p_product and c.charged_vat_percent is not null
        )),
        l.quantity, l.unit, l.unit_price, l.discount_percent, l.tax_region, t.vat_category,
        t.vat_percent, t.exemption_code
    from (
        select r.*, least(r.saved_at, r.sold_on, (
                select min(b.saved_at) from replaced_by_this(r.id) b
            )) as sold_at, sum(m.lines) over (
            order by r.saved_at desc, r.series_id desc, r.number desc
            rows between unbounded preceding and 1 preceding
        ) as lines_before
        from (
            select n.id, n.document_number, n.date, n.saved_at, n.series_id, n.number,
                case when n.recovers_number is not null then n.date::timestamp at time zone (
                    -- Once, and not for each document.
                    select c.time_zone from companies c where c.id = current_company()
                ) end as sold_on
            from documents n
            where n.company_id = current_company() and n.customer_id = p_customer
            order by n.saved_at desc, n.series_id desc, n.number desc limit 200
        ) r
            cross join lateral (
                select max(s.line_number) as lines from document_lines s
                where s.company_id = current_company() and s.document_id = r.id
            ) m
    ) d
        cross join lateral (
            select s.* from document_lines s
            where s.company_id = current_company() and s.document_id = d.id
                and s.product_id = p_product and s.corrects_line is null
                and (credited_line(d.id, s.line_number, null)).returned < s.quantity
                and case when p_with_price then
                    s.unit_price > 0 and s.discount_percent < 100 and not exists (
                        select from active_notes(d.id) n
                            join document_lines c
                                on c.company_id = current_company() and c.document_id = n.id
                        where c.corrects_line = s.line_number and not c.units_returned
                            and c.charged_vat_percent is null
                    ) and not exists (
                        -- Nor one that a note had lowered before the invoice was issued again.
                        select from replaced_by_this(d.id) b
                            cross join lateral active_notes(b.invoice) n
                            join document_lines c
                                on c.company_id = current_company() and c.document_id = n.id
                        where n.id <> all(b.undone) and c.product_id = p_product
                            and not c.units_returned and c.charged_vat_percent is null
                    )
                else
                    (s.unit_price > 0 and s.discount_percent < 100) or exists (
                        select from current_tax(d.id, s.line_number, null) v
                        where v.vat_percent > 0 or v.exemption_code = any(p_customer_reasons)
                    )
                end
            order by s.line_number limit 1
        ) l
        cross join lateral current_tax(d.id, l.line_number, null) t
    where coalesce(d.lines_before, 0) < 4000 and not exists (
        select from cancellations c
        where c.company_id = current_company() and c.document_id = d.id
    )
    order by d.sold_at desc, d.saved_at desc, d.series_id desc, d.number desc limit 1
$$;
