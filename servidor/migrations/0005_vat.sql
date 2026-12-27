-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Credit and debit notes that correct only the VAT of an invoice, because its rate was wrong
-- (Ofício-Circulado n.º 25131/2026, points 23 and 25). The price stays the same. From then on, the
-- line has the rate it should have had, and that's the one that later notes use.

alter table document_lines
    -- The rate that the line had before this note. The one it should have had is in `vat_category`
    -- and `vat_percent`.
    add column charged_vat_category text,
    add column charged_vat_percent numeric,
    -- What was left of the line, rounded, and its VAT at each of the two rates.
    add column vat_base numeric,
    add column charged_vat numeric,
    add column due_vat numeric,
    -- The notes over the invoice that counted when this one was issued, by number. Two documents can
    -- have the same time, and here the order matters.
    add column corrects_after text[],
    add constraint vat_corrections_are_complete check (
        num_nulls(charged_vat_category, charged_vat_percent, vat_base, charged_vat, due_vat,
            corrects_after) in (0, 6)
    ),
    add constraint vat_corrections_have_no_price check (
        charged_vat_percent is null
        or (corrects_line is not null and not units_returned and unit_price = 0
            and discount_percent = 0)
    );

alter table drafts
    -- Someone says that the price was agreed or announced without VAT. Only then can a final consumer
    -- be charged VAT that was missing (Ofício-Circulado n.º 25131/2026, points 59 to 61).
    add column price_without_vat boolean not null default false;

-- A line of a note that corrects only the VAT says the rate that the line of the invoice should have
-- had. The quantity and the amounts are worked out.
alter table draft_lines
    add column corrects_vat boolean not null default false,
    drop constraint product_comes_from_the_invoice,
    add constraint product_comes_from_the_invoice check (
        corrects_line is null
        or (product_id is null
            and (corrects_vat or num_nonnulls(vat_category, vat_percent, exemption_code) = 0))
    ),
    add constraint vat_corrections_have_no_amounts check (
        not corrects_vat
        or (corrects_line is not null
            and num_nonnulls(quantity, unit_price, units_returned) = 0 and discount_percent = 0)
    );

-- The same as before, with the new amounts as text.
create or replace function document_json(d documents) returns jsonb language sql stable
    return to_jsonb(d) || jsonb_build_object(
        'saved_at', epoch(d.saved_at),
        'net', d.net::text,
        'vat', d.vat::text,
        'gross', d.gross::text,
        'content_hash', encode(d.content_hash, 'hex'),
        'lines', (
            select coalesce(jsonb_agg(
                to_jsonb(l) || jsonb_build_object(
                    'quantity', l.quantity::text,
                    'unit_price', l.unit_price::text,
                    'discount_percent', l.discount_percent::text,
                    'vat_percent', l.vat_percent::text,
                    'charged_vat_percent', l.charged_vat_percent::text,
                    'vat_base', l.vat_base::text,
                    'charged_vat', l.charged_vat::text,
                    'due_vat', l.due_vat::text
                )
                order by l.line_number
            ), '[]')
            from document_lines l
            where l.company_id = current_company() and l.document_id = d.id
        )
    );

-- The lines of the notes over an invoice that correct only the VAT, and still count.
create function active_vat_corrections(p_invoice uuid, p_except uuid)
    returns table (document_number text, line document_lines) language sql stable as $$
    select n.document_number, l
    from active_notes(p_invoice) n
        join document_lines l on l.company_id = current_company() and l.document_id = n.id
    where l.charged_vat_percent is not null and n.id is distinct from p_except
$$;

-- The VAT that a line of an invoice should have, according to the last correction that counts. That's
-- the one that no other says it came after.
create function current_tax(
    p_invoice uuid, p_line smallint, p_except uuid,
    out vat_category text, out vat_percent numeric, out exemption_code text,
    out exemption_mention text
) language sql stable as $$
    with corrections as (
        select c.document_number, (c.line).* from active_vat_corrections(p_invoice, p_except) c
        where (c.line).corrects_line = p_line
    )
    select t.vat_category, t.vat_percent, t.exemption_code, t.exemption_mention
    from (
        select 1 as priority, c.vat_category, c.vat_percent, c.exemption_code, c.exemption_mention
        from corrections c
        where not exists (
            select from corrections later where c.document_number = any(later.corrects_after)
        )
        union all
        select 2, o.vat_category, o.vat_percent, o.exemption_code, o.exemption_mention
        from document_lines o
        where o.company_id = current_company() and o.document_id = p_invoice
            and o.line_number = p_line
    ) t
    order by t.priority limit 1
$$;

-- The same as before, without the notes that correct only the VAT. They don't credit a rate: they move
-- the line from one to another.
create or replace function credited_taxes(p_invoice uuid, p_except uuid)
    returns table (tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric)
    language sql stable as $$
    select t.tax_region, t.vat_category, t.vat_percent, sum(t.base), sum(t.vat)
    from active_notes(p_invoice) n,
        jsonb_to_recordset(n.taxes) as t(
            tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
        )
    where is_credit_note(n.document_number) and n.id is distinct from p_except
        and not exists (
            select from document_lines l
            where l.company_id = current_company() and l.document_id = n.id
                and l.charged_vat_percent is not null
        )
    group by t.tax_region, t.vat_category, t.vat_percent
$$;

-- What's left of an invoice at each rate, after the credit notes and the corrections of VAT. What the
-- debit notes add doesn't count (docs/duvidas-at.md, 7.3).
create function remaining_taxes(p_invoice uuid, p_except uuid)
    returns table (tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric)
    language sql stable as $$
    select t.tax_region, t.vat_category, trim_scale(t.vat_percent), sum(t.base), sum(t.vat)
    from (
        select i.* from documents d,
            jsonb_to_recordset(d.taxes) as i(
                tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
            )
        where d.company_id = current_company() and d.id = p_invoice
        union all
        select c.tax_region, c.vat_category, c.vat_percent, -c.base, -c.vat
        from credited_taxes(p_invoice, p_except) c
        union all
        select (v.line).tax_region, (v.line).charged_vat_category, (v.line).charged_vat_percent,
            -(v.line).vat_base, -(v.line).charged_vat
        from active_vat_corrections(p_invoice, p_except) v
        union all
        select (v.line).tax_region, (v.line).vat_category, (v.line).vat_percent, (v.line).vat_base,
            (v.line).due_vat
        from active_vat_corrections(p_invoice, p_except) v
    ) t
    group by t.tax_region, t.vat_category, trim_scale(t.vat_percent)
$$;

-- What a note has to say to give each line of an invoice the rate it should have had. `p_lines` has
-- the line, the category and the rate, in the order of the note.
--
-- It corrects everything that is left of the line. A note rounds the VAT of each rate only once, so
-- each line takes the difference that it makes in what is left at the two rates, and not its own VAT
-- rounded. If not, what is left could be a cent short of what a return of everything takes. The law
-- doesn't say what to do with the cents (docs/duvidas-at.md, 7.1). When nothing else is left at the
-- old rate, everything that is still there goes away. If not, the other lines keep what they need.
-- First what leaves each rate, and then what comes in, or the order of the lines would matter.
--
-- In a cheap line the difference can be zero, but it never goes the wrong way. The cent that is
-- missing goes to the next line of the same rate or, after the last one, to one before it.
create function vat_to_correct(p_invoice uuid, p_except uuid, p_lines jsonb)
    returns table (
        line smallint, quantity numeric, charged_vat_category text, charged_vat_percent numeric,
        vat_base numeric, charged_vat numeric, due_vat numeric
    ) language plpgsql stable as $$
declare
    wanted record;
    original record;
    -- What is left of each line, not rounded, and the rate it has. They change along the way.
    nets jsonb := '{}';
    rates jsonb := '{}';
    -- What is left at each rate, from the notes.
    bases jsonb := '{}';
    vats jsonb := '{}';
    old_rate text;
    new_rate text;
    net numeric;
    rate_net numeric;
    -- What the lines before couldn't take, by rate.
    carried jsonb := '{}';
    carry numeric;
    kept_base numeric;
    kept_vat numeric;
    found_lines jsonb[] := '{}';
    found jsonb;
    percent numeric;
    spare numeric;
begin
    for original in
        select o.line_number,
            greatest(line_net(o) - (credited_line(p_invoice, o.line_number, p_except)).net, 0) as net,
            concat_ws(' ', o.tax_region, t.vat_category, trim_scale(t.vat_percent)) as rate
        from document_lines o
            cross join lateral current_tax(p_invoice, o.line_number, p_except) t
        where o.company_id = current_company() and o.document_id = p_invoice
    loop
        nets := nets || jsonb_build_object(original.line_number, original.net);
        rates := rates || jsonb_build_object(original.line_number, original.rate);
    end loop;
    select jsonb_object_agg(r.rate, r.base), jsonb_object_agg(r.rate, r.vat) into bases, vats
        from (
            select concat_ws(' ', t.tax_region, t.vat_category, t.vat_percent) as rate, t.base, t.vat
            from remaining_taxes(p_invoice, p_except) t
        ) r;

    for wanted in
        select w.*, o.tax_region, o.quantity as sold, t.vat_category as old_category,
            t.vat_percent as old_percent,
            (credited_line(p_invoice, o.line_number, p_except)).returned
        from rows from (jsonb_to_recordset(p_lines) as (
                line smallint, vat_category text, vat_percent numeric
            )) with ordinality as w(line, vat_category, vat_percent, position)
            join document_lines o on o.company_id = current_company()
                and o.document_id = p_invoice and o.line_number = w.line
            cross join lateral current_tax(p_invoice, w.line, p_except) t
        order by w.position
    loop
        old_rate := rates ->> wanted.line::text;
        net := (nets ->> wanted.line::text)::numeric;
        select sum(n.value::numeric) into rate_net
            from jsonb_each_text(nets) n where rates ->> n.key = old_rate;

        vat_base := (bases ->> old_rate)::numeric;
        charged_vat := (vats ->> old_rate)::numeric;
        if net = 0 then
            vat_base := 0;
            charged_vat := 0;
        elsif rate_net > net then
            kept_base := round(rate_net - net, 2);
            kept_vat := round((rate_net - net) * wanted.old_percent * 0.01, 2);
            vat_base := greatest(least(round(rate_net, 2), vat_base) - kept_base, 0);
            charged_vat := greatest(
                least(round(rate_net * wanted.old_percent * 0.01, 2), charged_vat) - kept_vat, 0
            );
        end if;
        rates := rates - wanted.line::text;
        bases := bases || jsonb_build_object(old_rate, (bases ->> old_rate)::numeric - vat_base);
        vats := vats || jsonb_build_object(old_rate, (vats ->> old_rate)::numeric - charged_vat);
        found_lines := found_lines || jsonb_build_object(
            'line', wanted.line, 'category', wanted.old_category, 'percent', wanted.old_percent,
            'base', vat_base, 'charged', charged_vat, 'due_percent', wanted.vat_percent,
            'to', concat_ws(
                ' ', wanted.tax_region, wanted.vat_category, trim_scale(wanted.vat_percent)
            ),
            -- If they all came back for less than they cost, what's left is still of all of them.
            'quantity', coalesce(nullif(wanted.sold - wanted.returned, 0), wanted.sold)
        );
    end loop;

    for place in 1..coalesce(cardinality(found_lines), 0) loop
        found := found_lines[place];
        new_rate := found ->> 'to';
        net := (nets ->> (found ->> 'line'))::numeric;
        percent := (found ->> 'due_percent')::numeric;
        charged_vat := (found ->> 'charged')::numeric;
        select coalesce(sum(n.value::numeric), 0) into rate_net
            from jsonb_each_text(nets) n where rates ->> n.key = new_rate;
        carry := coalesce((carried ->> new_rate)::numeric, 0)
            + round((rate_net + net) * percent * 0.01, 2) - round(rate_net * percent * 0.01, 2);
        due_vat := case when percent < (found ->> 'percent')::numeric
            then greatest(least(carry, charged_vat), 0) else greatest(carry, charged_vat) end;
        carried := carried || jsonb_build_object(new_rate, carry - due_vat);
        rates := rates || jsonb_build_object(found ->> 'line', new_rate);
        found_lines[place] := found || jsonb_build_object('due', due_vat);
    end loop;

    for place in reverse cardinality(found_lines)..1 loop
        found := found_lines[place];
        new_rate := found ->> 'to';
        carry := (carried ->> new_rate)::numeric;
        spare := (found ->> 'charged')::numeric - (found ->> 'due')::numeric;
        -- Both have the same sign: too little is due after a credit, and too much after a debit.
        spare := sign(carry) * least(abs(carry), greatest(spare * sign(carry), 0));
        found_lines[place] := found
            || jsonb_build_object('due', (found ->> 'due')::numeric + spare);
        carried := carried || jsonb_build_object(new_rate, carry - spare);
    end loop;

    foreach found in array found_lines loop
        line := (found ->> 'line')::smallint;
        quantity := (found ->> 'quantity')::numeric;
        charged_vat_category := found ->> 'category';
        charged_vat_percent := (found ->> 'percent')::numeric;
        vat_base := (found ->> 'base')::numeric;
        charged_vat := (found ->> 'charged')::numeric;
        due_vat := (found ->> 'due')::numeric;
        return next;
    end loop;
end $$;

-- The rest of `check_correction`, for a note that corrects only the VAT.
create function check_vat_correction(note documents, lines document_lines[]) returns void
    language plpgsql as $$
declare
    invoice uuid := lines[1].corrects_document_id;
    is_credit boolean := is_credit_note(note.document_number);
begin
    -- It would be hard to say what is left after a note that also has returns.
    if exists (select from unnest(lines) l where l.charged_vat_percent is null)
        or (select count(distinct l.corrects_line) < count(*) from unnest(lines) l)
    then
        raise exception 'a note that corrects the VAT has each line once, and nothing else'
            using errcode = 'restrict_violation', constraint = 'correction_only_of_vat';
    end if;
    if exists (
        select from unnest(lines) l where l.vat_percent = l.charged_vat_percent
    ) then
        raise exception 'the rate is the one that the line already has'
            using errcode = 'restrict_violation', constraint = 'correction_of_rate';
    end if;
    -- Ofício-Circulado n.º 25131/2026, points 23 and 25.
    if exists (
        select from unnest(lines) l where (l.vat_percent < l.charged_vat_percent) <> is_credit
    ) then
        raise exception 'too much VAT goes in a credit note, and too little in a debit note'
            using errcode = 'restrict_violation', constraint = 'correction_in_right_note';
    end if;
    -- The rate of what it added would stay wrong, and a note can't correct another
    -- (docs/duvidas-at.md, 7.3).
    if exists (
        select from active_notes(invoice) n
            join document_lines l on l.company_id = current_company() and l.document_id = n.id
        where n.id <> note.id and not is_credit_note(n.document_number)
            and l.charged_vat_percent is null
            and l.corrects_line in (select w.corrects_line from unnest(lines) w)
    ) then
        raise exception 'the line has a debit note that has to be cancelled first'
            using errcode = 'restrict_violation', constraint = 'correction_before_debits';
    end if;
    -- In a cheap line the rounding can hide the difference, but not in all of them. And there has to be
    -- something left in each one, even if it's less than a cent.
    if (select bool_and(l.charged_vat = l.due_vat) from unnest(lines) l) or exists (
        select from unnest(lines) l
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice and o.line_number = l.corrects_line
        where line_net(o) <= (credited_line(invoice, o.line_number, note.id)).net
    ) then
        raise exception 'a line doesn''t change anything in the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_changes_something';
    end if;
    if exists (
        select from unnest(lines) l
            left join vat_to_correct(invoice, note.id, (
                select jsonb_agg(jsonb_build_object(
                    'line', w.corrects_line, 'vat_category', w.vat_category,
                    'vat_percent', w.vat_percent
                ) order by w.line_number) from unnest(lines) w
            )) v on v.line = l.corrects_line
        where (l.quantity, l.charged_vat_category, l.charged_vat_percent, l.vat_base,
                l.charged_vat, l.due_vat)
            is distinct from
            (v.quantity, v.charged_vat_category, v.charged_vat_percent, v.vat_base, v.charged_vat,
                v.due_vat)
    ) or (note.net, note.vat) <> (
        select 0, sum(abs(l.charged_vat - l.due_vat)) from unnest(lines) l
    ) then
        raise exception 'the VAT isn''t the one that is left to correct'
            using errcode = 'restrict_violation';
    end if;
    if exists (
        select from unnest(lines) l where l.corrects_after is distinct from array(
            select n.document_number from active_notes(invoice) n
            where n.id <> note.id order by n.document_number
        )
    ) then
        raise exception 'the note doesn''t say which ones came before'
            using errcode = 'restrict_violation';
    end if;
end $$;

-- The same as before, but the rates and what is left of each come after the corrections of VAT.
create or replace function check_correction(p_document jsonb) returns void language plpgsql as $$
declare
    note documents := jsonb_populate_record(
        -- These two have another format here.
        null::documents, p_document - 'saved_at' - 'content_hash'
    );
    kind text := split_part(note.document_number, ' ', 1);
    lines document_lines[] := array(
        select l from jsonb_populate_recordset(null::document_lines, p_document -> 'lines') l
        order by l.line_number
    );
    corrected uuid[] := array(select distinct l.corrects_document_id from unnest(lines) l);
    invoice documents;
    only_vat boolean := exists (select from unnest(lines) l where l.charged_vat_percent is not null);
begin
    if kind not in ('NC', 'ND') then
        -- 3.3.9: no returns in sales documents.
        if corrected <> array[null::uuid] then
            raise exception 'a sale doesn''t correct anything' using errcode = 'restrict_violation';
        end if;
        return;
    end if;
    -- 1.4 and 3.3.9: no sales in notes.
    if array_position(corrected, null) is not null then
        raise exception 'every line of a note has to correct something'
            using errcode = 'restrict_violation';
    end if;
    if cardinality(corrected) <> 1 then
        raise exception 'a note corrects one invoice' using errcode = 'restrict_violation';
    end if;
    select * into invoice from documents
        where company_id = current_company() and id = corrected[1];
    -- The signature covers the total, and the limits below only look at the VAT rates.
    if (note.net, note.vat) <> (
        select coalesce(sum(t.base), 0), coalesce(sum(t.vat), 0)
        from jsonb_to_recordset(note.taxes) as t(base numeric, vat numeric)
    ) then
        raise exception 'the VAT rates don''t add up to the total'
            using errcode = 'restrict_violation';
    end if;

    -- Portaria n.º 302/2016, annex I, 4.1.4.19.10.1.
    -- A debit note with a mistake is cancelled (docs/duvidas-at.md, 7.3).
    if split_part(invoice.document_number, ' ', 1) not in ('FT', 'FS', 'FR') then
        raise exception 'only invoices can be corrected'
            using errcode = 'restrict_violation', constraint = 'correction_of_invoice';
    end if;
    -- 3.3.7.
    if exists (
        select from cancellations
        where company_id = current_company() and document_id = invoice.id
    ) then
        raise exception 'the invoice was cancelled'
            using errcode = 'restrict_violation', constraint = 'correction_of_active';
    end if;
    -- Also 3.3.7, even if some units only come back later (docs/duvidas-at.md, 7.7). In a free
    -- invoice, only the units count.
    -- Each note rounds its base, so that one can be all gone before the lines are, or after.
    if kind = 'NC' and invoice.net > 0 and (
        invoice.net = (select sum(t.base) from credited_taxes(invoice.id, note.id) t)
        or not exists (
            select from document_lines o
            where o.company_id = current_company() and o.document_id = invoice.id
                and (credited_line(invoice.id, o.line_number, note.id)).net < line_net(o)
        )
    ) then
        raise exception 'the invoice was already credited in full'
            using errcode = 'restrict_violation', constraint = 'correction_of_something_left';
    end if;
    -- AT, frequently asked question 2769.
    -- The note that takes an invoice out of the scheme doesn't exist yet (docs/duvidas-at.md, 7.5).
    if note.cash_vat <> invoice.cash_vat then
        raise exception 'the invoice has another VAT scheme'
            using errcode = 'restrict_violation', constraint = 'correction_in_scheme';
    end if;
    -- Código do IVA, article 78(1).
    if note.date < invoice.date then
        raise exception 'the note is older than its invoice'
            using errcode = 'restrict_violation', constraint = 'correction_after_invoice';
    end if;

    -- It also covers an invoice or a line that doesn't exist in this company.
    if (note.customer_id, note.customer_code, note.customer_nif, note.customer_name,
            note.customer_address, note.customer_city, note.customer_postal_code,
            note.customer_country)
        is distinct from
        (invoice.customer_id, invoice.customer_code, invoice.customer_nif, invoice.customer_name,
            invoice.customer_address, invoice.customer_city, invoice.customer_postal_code,
            invoice.customer_country)
    then
        raise exception 'the customer isn''t the one in the invoice'
            using errcode = 'restrict_violation';
    end if;
    -- Without a correction of VAT in between, the rate is the one of the invoice.
    if exists (
        select from unnest(lines) l
        where not exists (
            select from document_lines o
                cross join lateral current_tax(invoice.id, o.line_number, note.id) t
            where o.company_id = current_company() and o.document_id = invoice.id
                and o.line_number = l.corrects_line
                and invoice.document_number = l.corrects_document_number
                and (o.product_id, o.product_code, o.product_kind, o.product_description, o.unit,
                        o.tax_region)
                    = (l.product_id, l.product_code, l.product_kind, l.product_description, l.unit,
                        l.tax_region)
                and (
                    l.charged_vat_percent is not null
                    or (t.vat_category, t.vat_percent, t.exemption_code, t.exemption_mention)
                        is not distinct from
                        (l.vat_category, l.vat_percent, l.exemption_code, l.exemption_mention)
                )
        )
    ) then
        raise exception 'a line isn''t the one in the invoice'
            using errcode = 'restrict_violation';
    end if;

    -- The rates depend on the order of the notes, so the dates can't say otherwise. If not, a return of
    -- January could use a rate that was only corrected in February.
    if exists (
        select from active_notes(invoice.id) n
        where n.id <> note.id and n.date > note.date and (only_vat or exists (
            select from document_lines l
            where l.company_id = current_company() and l.document_id = n.id
                and l.charged_vat_percent is not null
        ))
    ) then
        raise exception 'the note is older than others that it counts with'
            using errcode = 'restrict_violation', constraint = 'correction_in_order';
    end if;
    if only_vat then
        perform check_vat_correction(note, lines);
        return;
    end if;

    -- 3.3.9: a debit note brings nothing back.
    if kind = 'ND' and exists (select from unnest(lines) l where l.units_returned) then
        raise exception 'a debit note doesn''t return units'
            using errcode = 'restrict_violation', constraint = 'correction_returns_units';
    end if;
    -- Otherwise a note could go on after everything was credited (3.3.7).
    if exists (select from unnest(lines) l where l.quantity <= 0) then
        raise exception 'each line of a note needs a quantity'
            using errcode = 'restrict_violation', constraint = 'correction_has_quantity';
    end if;
    -- For the same reason. It would take neither units nor value from the invoice, or so little that
    -- the rounding hides it.
    if exists (select from unnest(lines) l where not l.units_returned and line_net(l) = 0)
        or (
            note.net = 0 and note.vat = 0
            and not exists (select from unnest(lines) l where l.units_returned)
        )
    then
        raise exception 'a line doesn''t change anything in the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_changes_something';
    end if;
    -- 3.2.7. No more units come back than the ones that were sold. If they came back for less, the
    -- rest can be credited later. A debit note only charges the ones that stay with the customer:
    -- others would be a new sale (3.3.9), even if they were left out by mistake (docs/duvidas-at.md,
    -- 7.6). It can still undo a discount, even one of everything: 3.3.7 only forbids credit notes
    -- there.
    if exists (
        select from (
            select l.corrects_line as line,
                coalesce(sum(l.quantity) filter (where l.units_returned), 0) as returned,
                coalesce(max(l.quantity) filter (where not l.units_returned), 0) as kept
            from unnest(lines) l group by l.corrects_line
        ) n
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = n.line
            cross join lateral (
                select (credited_line(invoice.id, n.line, note.id)).returned + n.returned as returned
            ) t
        where case when kind = 'NC' then greatest(t.returned, n.kept) else t.returned + n.kept end
            > o.quantity
    ) then
        raise exception 'the quantity is more than what''s left of the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_quantity';
    end if;
    -- What a debit note adds has no limit, and can't be credited (docs/duvidas-at.md, 7.3).
    if kind = 'ND' then
        return;
    end if;
    if exists (
        select from unnest(lines) l
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = l.corrects_line
        where l.unit_price * (100 - l.discount_percent) > o.unit_price * (100 - o.discount_percent)
    ) then
        raise exception 'the price is higher than in the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_price';
    end if;
    -- After a discount, the units that come back are worth less.
    if exists (
        select from (
            select l.corrects_line as line, sum(line_net(l)) as net
            from unnest(lines) l group by l.corrects_line
        ) n
            join document_lines o on o.company_id = current_company()
                and o.document_id = invoice.id and o.line_number = n.line
        where (credited_line(invoice.id, n.line, note.id)).net + n.net > line_net(o)
    ) then
        raise exception 'the value is more than what''s left of the line'
            using errcode = 'restrict_violation', constraint = 'correction_within_value';
    end if;
    -- With the quantities and the values above, only the rounding of each note can get here
    -- (docs/duvidas-at.md, 7.1).
    if exists (
        select from jsonb_to_recordset(note.taxes) as c(
            tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
        )
        where not exists (
            select from remaining_taxes(invoice.id, note.id) r
            where (r.tax_region, r.vat_category, r.vat_percent)
                    = (c.tax_region, c.vat_category, c.vat_percent)
                and r.base >= c.base and r.vat >= c.vat
        )
    ) then
        raise exception 'the total is more than what''s left of the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_total';
    end if;
end $$;

-- Whether it's a debit note over the price. Nothing that is left of the invoice depends on it.
create function only_adds_value(p_document uuid, p_number text) returns boolean language sql stable
    return not is_credit_note(p_number) and not exists (
        select from document_lines l
        where l.company_id = current_company() and l.document_id = p_document
            and l.charged_vat_percent is not null
    );

-- Whether there are notes that were issued after this one and depend on it. A correction of VAT counts
-- with every credit note before it, and what is credited after it counts with the correction.
create function has_later_notes(p_document uuid) returns boolean language sql stable
    return exists (
        select from documents d
            cross join lateral (
                select distinct l.corrects_document_id as invoice from document_lines l
                where l.company_id = current_company() and l.document_id = d.id
                    and l.corrects_document_id is not null
            ) i
            cross join lateral active_notes(i.invoice) n
        where d.company_id = current_company() and d.id = p_document and n.id <> d.id
            and (
                exists (
                    select from document_lines l
                    where l.company_id = current_company() and l.document_id = n.id
                        and d.document_number = any(l.corrects_after)
                        -- Without this one, what was left to correct would be the same.
                        and not only_adds_value(d.id, d.document_number)
                )
                or exists (
                    select from document_lines l
                    where l.company_id = current_company() and l.document_id = d.id
                        and n.document_number <> all(l.corrects_after)
                        -- It only counts with the rate of its own lines.
                        and (not only_adds_value(n.id, n.document_number) or exists (
                            select from document_lines a
                            where a.company_id = current_company() and a.document_id = n.id
                                and a.corrects_line = l.corrects_line
                        ))
                )
            )
    );

-- The same as before, and also not while there are later notes that depend on it.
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
    return new;
end $$;

-- The same as before, but the rates come after the corrections of VAT, and the lines that correct it
-- show what they would change.
create or replace function draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'series_id', d.series_id,
            'date', d.date,
            'cash_vat', (
                select s.cash_vat from series s
                where s.company_id = current_company() and s.id = d.series_id
            ),
            'customer', case
                when d.corrects_document_id is null then (
                    select to_jsonb(c) from customers c
                    where c.company_id = current_company() and c.id = d.customer_id
                )
                when i.customer_id is not null then jsonb_build_object(
                    'id', i.customer_id,
                    'code', i.customer_code,
                    'nif', i.customer_nif,
                    'name', i.customer_name,
                    'address', i.customer_address,
                    'city', i.customer_city,
                    'postal_code', i.customer_postal_code,
                    'country', i.customer_country
                )
            end,
            'corrects', case when d.corrects_document_id is not null then jsonb_build_object(
                'id', i.id,
                'document_number', i.document_number,
                'date', i.date,
                'last_saved_at', last_saved_at(i.id),
                'reason', d.correction_reason,
                'price_without_vat', d.price_without_vat,
                'cancelled', exists (
                    select from cancellations c
                    where c.company_id = current_company() and c.document_id = i.id
                ),
                'taxes', i.taxes,
                'credited', (
                    select coalesce(jsonb_agg(
                        to_jsonb(t) || jsonb_build_object(
                            'vat_percent', t.vat_percent::text,
                            'base', t.base::text,
                            'vat', t.vat::text
                        )
                        order by t.tax_region, t.vat_category, t.vat_percent
                    ), '[]')
                    from credited_taxes(i.id, null) t
                ),
                'left', (
                    select coalesce(jsonb_agg(
                        to_jsonb(t) || jsonb_build_object(
                            'vat_percent', t.vat_percent::text,
                            'base', t.base::text,
                            'vat', t.vat::text
                        )
                        order by t.tax_region, t.vat_category, t.vat_percent
                    ), '[]')
                    from remaining_taxes(i.id, null) t where (t.base, t.vat) <> (0, 0)
                ),
                'notes', (
                    select coalesce(jsonb_agg(n.document_number order by n.document_number), '[]')
                    from active_notes(i.id) n
                )
            ) end,
            'lines', (
                select coalesce(jsonb_agg(
                    to_jsonb(l) || jsonb_build_object(
                        'quantity', l.quantity::text,
                        'unit_price', l.unit_price::text,
                        'discount_percent', l.discount_percent::text,
                        'vat_percent', l.vat_percent::text,
                        'product', (
                            select to_jsonb(p) from products p
                            where p.company_id = current_company() and p.id = l.product_id
                        )
                    ) || case when o.line_number is null then '{}' else jsonb_build_object(
                        'product', jsonb_build_object(
                            'id', o.product_id,
                            'code', o.product_code,
                            'kind', o.product_kind,
                            'description', o.product_description,
                            'unit', o.unit
                        ),
                        'description', coalesce(l.description, o.description),
                        'tax_region', o.tax_region,
                        'vat_category', t.vat_category,
                        'vat_percent', t.vat_percent::text,
                        'exemption_code', t.exemption_code,
                        'corrects', jsonb_build_object(
                            'line_number', o.line_number,
                            'quantity', o.quantity::text,
                            'unit_price', o.unit_price::text,
                            'discount_percent', o.discount_percent::text,
                            'exemption_mention', t.exemption_mention,
                            'returned_quantity',
                                (credited_line(i.id, o.line_number, null)).returned::text,
                            'credited_net',
                                (credited_line(i.id, o.line_number, null)).net::text
                        )
                    ) end || case when v.line is null then '{}' else jsonb_build_object(
                        'quantity', v.quantity::text,
                        'unit_price', '0',
                        'vat_category', l.vat_category,
                        'vat_percent', l.vat_percent::text,
                        'exemption_code', l.exemption_code,
                        'vat_correction', jsonb_build_object(
                            'charged_vat_category', v.charged_vat_category,
                            'charged_vat_percent', v.charged_vat_percent::text,
                            'vat_base', v.vat_base::text,
                            'charged_vat', v.charged_vat::text,
                            'due_vat', v.due_vat::text
                        )
                    ) end
                    order by l.line_number
                ), '[]')
                from draft_lines l
                    left join document_lines o on o.company_id = current_company()
                        and o.document_id = i.id and o.line_number = l.corrects_line
                    left join lateral current_tax(i.id, o.line_number, null) t
                        on o.line_number is not null
                    left join vat_to_correct(i.id, null, (
                        select coalesce(jsonb_agg(jsonb_build_object(
                            'line', w.corrects_line, 'vat_category', w.vat_category,
                            'vat_percent', coalesce(w.vat_percent, 0)
                        ) order by w.line_number), '[]')
                        from draft_lines w
                            join document_lines c on c.company_id = current_company()
                                and c.document_id = i.id and c.line_number = w.corrects_line
                        where w.company_id = current_company() and w.draft_id = d.id
                            and w.corrects_vat
                            -- A line that is there twice is refused later.
                            and not exists (
                                select from draft_lines other
                                where other.company_id = current_company()
                                    and other.draft_id = d.id and other.corrects_vat
                                    and other.corrects_line = w.corrects_line
                                    and other.line_number < w.line_number
                            )
                    )) v on l.corrects_vat and v.line = l.corrects_line
                where l.company_id = current_company() and l.draft_id = d.id
            )
        )
        from drafts d
            left join documents i
                on i.company_id = current_company() and i.id = d.corrects_document_id
        where d.company_id = current_company() and d.id = p_draft
    );
