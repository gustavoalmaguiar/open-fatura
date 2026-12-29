-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Each credit note takes the cents that the ones before it rounded away. The rule and where it comes from are in
-- `Credited::settle`, in motor/src/totals.rs, which works out the amounts. This only checks them.

-- What the credit notes other than this one took from an invoice at each rate, and what they left. The nets
-- keep ten decimal places, as in the engine, which can't hold every digit that this could have. The rest is in
-- cents, and comes from the documents.
--
-- The rate of each line is the one of `current_tax`, but for all of them at once, and the rest is the one of
-- `remaining_taxes`, without reading the notes again. Each note asks this four times, so in PL/pgSQL, which keeps the
-- plan: working it out took longer than the answer.
create function credited_so_far(p_invoice uuid, p_except uuid)
    returns table (
        tax_region text, vat_category text, vat_percent numeric, net numeric, base numeric, vat numeric,
        net_left numeric, base_left numeric, vat_left numeric
    ) language plpgsql stable as $$
#variable_conflict use_column
begin
    return query
    with credited as (
        select l.corrects_line, l.tax_region, l.vat_category, trim_scale(l.vat_percent) as vat_percent,
            sum(line_net(l)) as net
        from active_notes(p_invoice) n
            join document_lines l on l.company_id = current_company() and l.document_id = n.id
        where is_credit_note(n.document_number) and n.id is distinct from p_except
            and l.charged_vat_percent is null
        group by l.corrects_line, l.tax_region, l.vat_category, trim_scale(l.vat_percent)
    ), corrections as materialized (
        select c.document_number, (c.line).* from active_vat_corrections(p_invoice, p_except) c
    ), taken as materialized (
        select x.tax_region, x.vat_category, trim_scale(x.vat_percent) as vat_percent,
            sum(x.base) as base, sum(x.vat) as vat
        from credited_taxes(p_invoice, p_except) x
        group by x.tax_region, x.vat_category, trim_scale(x.vat_percent)
    ), rest as (
        -- The same as `remaining_taxes`, without reading the notes again.
        select r.tax_region, r.vat_category, trim_scale(r.vat_percent) as vat_percent,
            sum(r.base) as base, sum(r.vat) as vat
        from (
            select i.* from documents d,
                jsonb_to_recordset(d.taxes) as i(
                    tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
                )
            where d.company_id = current_company() and d.id = p_invoice
            union all
            select x.tax_region, x.vat_category, x.vat_percent, -x.base, -x.vat from taken x
            union all
            select v.tax_region, v.charged_vat_category, v.charged_vat_percent, -v.vat_base,
                -v.charged_vat
            from corrections v
            union all
            select v.tax_region, v.vat_category, v.vat_percent, v.vat_base, v.due_vat
            from corrections v
        ) r
        group by r.tax_region, r.vat_category, trim_scale(r.vat_percent)
    ), corrected as (
        select distinct on (c.corrects_line) c.corrects_line, c.vat_category, c.vat_percent
        from corrections c
        where not exists (
            select from corrections later
            where later.corrects_line = c.corrects_line and c.document_number = any(later.corrects_after)
        )
        order by c.corrects_line
    ), lines as (
        select o.tax_region, coalesce(k.vat_category, o.vat_category) as vat_category,
            trim_scale(coalesce(k.vat_percent, o.vat_percent)) as vat_percent,
            sum(greatest(line_net(o) - coalesce(c.net, 0), 0)) as net_left
        from document_lines o
            left join corrected k on k.corrects_line = o.line_number
            left join (
                select corrects_line, sum(net) as net from credited group by corrects_line
            ) c on c.corrects_line = o.line_number
        where o.company_id = current_company() and o.document_id = p_invoice
        group by 1, 2, 3
    )
    select l.tax_region, l.vat_category, l.vat_percent, round(coalesce(c.net, 0), 10),
        coalesce(t.base, 0), coalesce(t.vat, 0), round(l.net_left, 10), coalesce(r.base, 0),
        coalesce(r.vat, 0)
    from lines l
        left join (
            select c.tax_region, c.vat_category, c.vat_percent, sum(c.net) as net from credited c
            group by c.tax_region, c.vat_category, c.vat_percent
        ) c using (tax_region, vat_category, vat_percent)
        left join taken t using (tax_region, vat_category, vat_percent)
        left join rest r using (tax_region, vat_category, vat_percent);
end $$;

-- What one more note takes at a rate, as in `Credited::settle`. `so_far` has the notes before it.
create function settle(
    so_far_net numeric, so_far_base numeric, so_far_vat numeric, net_left numeric, base_left numeric,
    vat_left numeric, vat_percent numeric, net numeric, out base numeric, out vat numeric
) language sql immutable as $$
    select
        case when net_left - n.short < 0.000001 then base_left
            else greatest(least(round(so_far_net + n.short, 2) - so_far_base, base_left), 0) end,
        case when net_left - n.short < 0.000001 then vat_left
            else greatest(least(
                round((so_far_net + n.short) * vat_percent * 0.01, 2) - so_far_vat, vat_left
            ), 0) end
    from (select round(net, 10) as short) n
$$;

-- An invoice is credited in full when neither its base nor its VAT are left. The base used to be enough, and with
-- prices of less than a cent it can end before the VAT does: whoever gave the last units back couldn't take the
-- last cent. The function is long, and only this changes. It never refuses more than it did.
-- By itself, so that it's only worked out when the base is over.
create function has_vat_left(p_invoice uuid, p_except uuid) returns boolean
    language plpgsql stable as $$
begin
    return exists (select from remaining_taxes(p_invoice, p_except) r where r.vat <> 0);
end $$;

do $do$
declare
    body text := pg_get_functiondef('check_correction(jsonb)'::regprocedure);
    only_base constant text :=
        'invoice.net = (select sum(t.base) from credited_taxes(invoice.id, note.id) t)';
begin
    if strpos(body, only_base) = 0 then
        raise exception 'check_correction isn''t the one that this changes';
    end if;
    execute replace(body, only_base, only_base || ' and not has_vat_left(invoice.id, note.id)');
end $do$;

-- A draft asks this for every note, and most of them correct no VAT. It worked out all the lines of the invoice to
-- answer with nothing.
do $do$
declare
    body text := pg_get_functiondef('vat_to_correct(uuid, uuid, jsonb)'::regprocedure);
    start constant text := 'begin
    for original in';
begin
    if strpos(body, start) = 0 then
        raise exception 'vat_to_correct isn''t the one that this changes';
    end if;
    execute replace(body, start, 'begin
    if jsonb_array_length(p_lines) = 0 then
        return;
    end if;
    for original in');
end $do$;

-- The other limits stay as they were.
alter function check_correction(jsonb) rename to check_correction_limits;

create function check_correction(p_document jsonb) returns void language plpgsql as $$
declare
    note documents;
    invoice uuid;
begin
    perform check_correction_limits(p_document);
    note := jsonb_populate_record(
        -- These two have another format here.
        null::documents, p_document - 'saved_at' - 'content_hash'
    );
    -- What a debit note adds has no limit, and a correction of VAT has its own cents.
    if not is_credit_note(note.document_number) or exists (
        select from jsonb_array_elements(p_document -> 'lines') l
        where l ->> 'charged_vat_percent' is not null
    ) then
        return;
    end if;
    invoice := (p_document #>> '{lines,0,corrects_document_id}')::uuid;
    if exists (
        select from (
            select l.tax_region, l.vat_category, trim_scale(l.vat_percent) as vat_percent,
                sum(round(line_net(l), 10)) as net
            from jsonb_populate_recordset(null::document_lines, p_document -> 'lines') l
            group by l.tax_region, l.vat_category, trim_scale(l.vat_percent)
        ) l
            join credited_so_far(invoice, note.id) c using (tax_region, vat_category, vat_percent)
            cross join lateral settle(
                c.net, c.base, c.vat, c.net_left, c.base_left, c.vat_left, vat_percent, l.net
            ) s
            left join jsonb_to_recordset(note.taxes) as t(
                tax_region text, vat_category text, vat_percent numeric, base numeric, vat numeric
            ) using (tax_region, vat_category, vat_percent)
        where (t.base, t.vat) is distinct from (s.base, s.vat)
    ) then
        raise exception 'the note doesn''t take the cents that the ones before it left'
            using errcode = 'restrict_violation';
    end if;
end $$;
