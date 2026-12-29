-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The base and the VAT of each rate keep ten decimal places, and only the total of a document is rounded (Despacho
-- n.º 8632/2014, 2.6.7 and 3.2.3). What was issued before has two, and stays as it is.

-- Each document says by which of the two rules it was made, because its page has to stay the same. The older ones have
-- nothing here, and neither does their hash. `not valid` leaves them as they are, and nothing new gets in without it.
alter table documents add column exact_amounts boolean;
alter table documents add constraint documents_are_exact
    check (exact_amounts is not null and exact_amounts) not valid;

alter table documents
    drop constraint documents_net_check,
    drop constraint documents_vat_check,
    drop constraint documents_total,
    add constraint documents_net_check
        check (net >= 0 and net < 'infinity' and scale(net) between 2 and 10),
    add constraint documents_vat_check
        check (vat >= 0 and vat < 'infinity' and scale(vat) between 2 and 10),
    add constraint documents_total check (gross = round(net + vat, 2) and scale(gross) = 2);

-- What is left of the total of an invoice, in cents, after the credit notes and the corrections of VAT other than
-- `p_except`. What the debit notes add to the price doesn't count (docs/duvidas-at.md, 7.3).
--
-- Each note asks this and the next two several times. So they are in PL/pgSQL, which keeps the plan, and read the notes
-- of the invoice first: otherwise Postgres asked every document whether it only adds value.
create function gross_left(p_invoice uuid, p_except uuid) returns numeric
    language plpgsql stable as $$
begin
    return (
        with notes as materialized (
            select n.id, n.document_number, n.gross from active_notes(p_invoice) n
            where n.id is distinct from p_except
        )
        select d.gross - coalesce((
            select sum(case when is_credit_note(n.document_number) then n.gross else -n.gross end)
            from notes n
            where not only_adds_value(n.id, n.document_number)
        ), 0)
        from documents d where d.company_id = current_company() and d.id = p_invoice
    );
end $$;

-- Whether an invoice was credited in full, by notes other than `p_except` (Despacho n.º 8632/2014, 3.3.7): nothing is
-- left in its lines. Its total can be over before that, with prices of less than a cent, and the units that are still
-- out can come back in a note of zero. It never looks at the bases of the notes, which can end a little away from the
-- one of the invoice (docs/duvidas-at.md, 7.1). In an invoice that charged nothing, only the units count.
--
-- Some prices never end, such as a third, so less than a tenth of a cent in the whole invoice is nothing, as in the
-- engine. Without a total left, nor units, so is any value: a note just for that would be worth zero.
create function is_credited_in_full(p_invoice uuid, p_except uuid) returns boolean
    language plpgsql stable as $$
declare
    charged numeric := (
        select d.gross from documents d where d.company_id = current_company() and d.id = p_invoice
    );
begin
    return (
        with credits as materialized (
            select l.corrects_line as line, sum(line_net(l)) as net,
                sum(l.quantity) filter (where l.units_returned) as returned
            from active_notes(p_invoice) n
                join document_lines l on l.company_id = current_company() and l.document_id = n.id
            where is_credit_note(n.document_number) and n.id is distinct from p_except
                and l.charged_vat_percent is null
            group by l.corrects_line
        )
        select coalesce(
            case when charged > 0
                then not bool_or(l.has_units and l.value >= 0.000001)
                    and (sum(l.value) < 0.001 or gross_left(p_invoice, p_except) = 0)
                else not bool_or(l.has_units) end,
            false
        )
        from (
            select greatest(line_net(o) - coalesce(c.net, 0), 0) as value,
                coalesce(c.returned, 0) < o.quantity as has_units
            from document_lines o left join credits c on c.line = o.line_number
            where o.company_id = current_company() and o.document_id = p_invoice
        ) l
    );
end $$;

-- What the screens show as left of an invoice, at each rate. The base of a rate whose lines have nothing left can still
-- be up to a cent away, and nobody can credit that.
create function left_to_credit(p_invoice uuid)
    returns table (tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric)
    language plpgsql stable as $$
begin
    if not is_credited_in_full(p_invoice, null) then
        return query select c.tax_region, c.vat_category, c.vat_percent,
                as_money(greatest(c.base_left, 0)), as_money(c.vat_left)
            from credited_so_far(p_invoice, null) c
            where c.net_left >= 0.001 or c.vat_left <> 0;
    end if;
end $$;

-- As in `Credited::part`, before the bases move for the total.
create or replace function settle(
    so_far_net numeric, so_far_base numeric, so_far_vat numeric, net_left numeric, base_left numeric,
    vat_left numeric, vat_percent numeric, net numeric, out base numeric, out vat numeric
) language sql immutable as $$
    select
        case when net_left - n.short < 0.001 then greatest(base_left, 0)
            else greatest(least(so_far_net + n.short - so_far_base, base_left), 0) end,
        case when net_left - n.short < 0.001 then vat_left
            else greatest(least(
                round((so_far_net + n.short) * vat_percent * 0.01, 10) - so_far_vat, vat_left
            ), 0) end
    from (select round(net, 10) as short) n
$$;

-- What an invoice has to have left of its total after a note, as in the `settle` of the engine, which says why.
-- `in_lines` and `vat_left` are what it has before the note, `stays` is what the note leaves in the lines, and `vat` is
-- the one of the note. The division is of whole numbers, as in the engine: any other rounds in its own way.
create function total_after(
    total_left numeric, in_lines numeric, stays numeric, vat_left numeric, vat numeric
) returns numeric language sql immutable
    return case when stays < 0.001 then 0 else greatest(least(
        round(greatest(
            stays + vat_left - vat + sign(total_left - in_lines - vat_left) * 0.0000000001 * div(
                greatest(abs(total_left - in_lines - vat_left) - 0.005, 0) * 10000000000
                    * (stays * 10000000000),
                in_lines * 10000000000
            ), 0), 2),
        -- The VAT of this note has to fit in its total, which so can't be below zero either.
        ceil((total_left + 0.005 - vat) * 100) * 0.01 - 0.01
    ), 0) end;

-- These functions are long, and only this changes in each one.
create function replace_in(p_function regprocedure, p_old text, p_new text, p_times integer)
    returns void language plpgsql as $$
declare
    body text := pg_get_functiondef(p_function);
    times integer := (length(body) - length(replace(body, p_old, ''))) / length(p_old);
begin
    if times <> p_times then
        raise exception '% has "%" % times', p_function, p_old, times;
    end if;
    execute replace(body, p_old, p_new);
end $$;

-- With two decimal places, or as many more as it needs, as the engine writes them.
create function as_money(amount numeric) returns numeric language sql immutable
    return case when min_scale(amount) < 2 then round(amount, 2) else trim_scale(amount) end;

select replace_in(f, 'sum(t.base), sum(t.vat)', 'as_money(sum(t.base)), as_money(sum(t.vat))', 1)
from unnest(array['credited_taxes(uuid, uuid)', 'remaining_taxes(uuid, uuid)']::regprocedure[]) f;
select replace_in(
    'vat_to_correct(uuid, uuid, jsonb)', $$ := (found ->> '$$ || field || $$')::numeric;$$,
    $$ := as_money((found ->> '$$ || field || $$')::numeric);$$, times
) from (values ('charged', 2), ('due', 1)) as v(field, times);
-- The notes before can have taken a little more than the base.
select replace_in(
    'vat_to_correct(uuid, uuid, jsonb)', $$ := (found ->> 'base')::numeric;$$,
    $$ := as_money(greatest((found ->> 'base')::numeric, 0));$$, 1
);

select replace_in(
    'draft_json(uuid)', 'FROM remaining_taxes(i.id, NULL::uuid) t(', 'FROM left_to_credit(i.id) t(', 1
);

-- The VAT to correct in each line has no cents to share any more.
select replace_in('vat_to_correct(uuid, uuid, jsonb)', ', 2)', ', 10)', 6);

-- The VAT of a note that gives something back never passes what is left at its rate. Its base can, because it moves for
-- the total, and `check_correction` sees how far below.
select replace_in(
    'check_correction_limits(jsonb)', 'r.base >= c.base and', '', 1
);

do $do$
declare
    body text := pg_get_functiondef('check_correction_limits(jsonb)'::regprocedure);
    first integer := strpos(body, 'if kind = ''NC'' and invoice.net > 0 and (');
    last integer := strpos(body, 'raise exception ''the invoice was already credited in full''');
begin
    if first = 0 or last < first then
        raise exception 'check_correction_limits isn''t the one that this changes';
    end if;
    execute substr(body, 1, first - 1)
        || 'if kind = ''NC'' and is_credited_in_full(invoice.id, note.id) then'
        || E'\n        ' || substr(body, last);
end $do$;

-- A total of zero changes nothing, even if the base has a fraction of a cent, and such notes could go on forever.
select replace_in(
    'check_correction_limits(jsonb)', 'note.net = 0 and note.vat = 0', 'note.gross = 0', 1
);

drop function replace_in;
-- Only `check_correction_limits` asked this, and now it asks `is_credited_in_full`.
drop function has_vat_left(uuid, uuid);

create or replace function check_correction(p_document jsonb) returns void language plpgsql as $$
declare
    note documents;
    invoice uuid;
    left_after numeric;
    in_lines numeric;
    stays numeric;
    vat_left numeric;
    exact_vat numeric;
    wanted_base numeric;
    moved numeric;
    -- What the invoice has to have left of its total after this note.
    kept numeric;
    is_other boolean;
begin
    perform check_correction_limits(p_document);
    note := jsonb_populate_record(
        -- These two have another format here.
        null::documents, p_document - 'saved_at' - 'content_hash'
    );
    if note.gross = 0 and exists (
        select from jsonb_array_elements(p_document -> 'lines') l
        where l ->> 'charged_vat_percent' is not null
    ) then
        raise exception 'the note corrects less than a cent'
            using errcode = 'restrict_violation', constraint = 'correction_changes_something';
    end if;
    if not is_credit_note(note.document_number) then
        return;
    end if;
    invoice := (p_document #>> '{lines,0,corrects_document_id}')::uuid;
    left_after := gross_left(invoice, note.id) - note.gross;
    if left_after < 0 then
        raise exception 'the total is more than what''s left of the invoice'
            using errcode = 'restrict_violation', constraint = 'correction_within_total';
    end if;
    -- The rest is for what comes back. A correction of VAT has its own amounts.
    if exists (
        select from jsonb_array_elements(p_document -> 'lines') l
        where l ->> 'charged_vat_percent' is not null
    ) then
        return;
    end if;
    -- The same as `settle`, in motor/src/totals.rs, which says why. The rate of each line was already compared with the
    -- one of the invoice.
    with rates as materialized (
        select c.*, l.net as taken, s.base as wanted_base, s.vat as exact_vat, t.base as note_base,
            coalesce(t.vat, 0) as note_vat
        from credited_so_far(invoice, note.id) c
            left join (
                select l.tax_region, l.vat_category, trim_scale(l.vat_percent) as vat_percent,
                    sum(round(line_net(l), 10)) as net
                from jsonb_populate_recordset(null::document_lines, p_document -> 'lines') l
                group by l.tax_region, l.vat_category, trim_scale(l.vat_percent)
            ) l using (tax_region, vat_category, vat_percent)
            cross join lateral settle(
                c.net, c.base, c.vat, c.net_left, c.base_left, c.vat_left, vat_percent, l.net
            ) s
            left join jsonb_to_recordset(note.taxes) as t(
                tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
            ) using (tax_region, vat_category, vat_percent)
    )
    select sum(r.net_left), sum(greatest(r.net_left - coalesce(r.taken, 0), 0)), sum(r.vat_left),
        coalesce(sum(r.exact_vat) filter (where r.taken is not null), 0),
        coalesce(sum(r.wanted_base) filter (where r.taken is not null), 0),
        coalesce(sum(abs(r.note_base - r.wanted_base)) filter (where r.taken is not null), 0),
        coalesce(bool_or(r.note_vat > r.exact_vat or r.note_base is null)
            filter (where r.taken is not null), false)
    into in_lines, stays, vat_left, exact_vat, wanted_base, moved, is_other
    from rates r;
    kept := total_after(left_after + note.gross, in_lines, stays, vat_left, exact_vat);
    -- From the first to the last amount that rounds to the total of the note.
    exact_vat := least(exact_vat, left_after + note.gross - kept + 0.0049999999);
    wanted_base := greatest(least(
        wanted_base, left_after + note.gross - kept + 0.0049999999 - exact_vat
    ), left_after + note.gross - kept - 0.005 - exact_vat, 0) - wanted_base;
    if is_other or left_after <> kept or note.vat <> exact_vat or moved <> abs(wanted_base) then
        raise exception 'the note doesn''t take what the ones before it left'
            using errcode = 'restrict_violation';
    end if;
end $$;
