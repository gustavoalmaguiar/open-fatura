-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What is owed of an invoice and of the debit notes that corrected its VAT depends on all of them, so it's worked out once
-- for all. Before, each one read all the others again, and an invoice with 500 notes took minutes.

-- The invoice of a debit note that corrected its VAT, if the note still counts. Any other document is by itself. The ones
-- with the same one are the ones that `settled_together` gives for any of them.
create function settled_with(p_document uuid) returns uuid language plpgsql stable as $$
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
        return invoice_of(p_document);
    end if;
    return p_document;
end $$;

-- What `document_balance` says of each document that `settled_together` gives, all at once. The rules are written there
-- (0034_invoice_receipts.sql), and here nothing changes in them.
create function balances_together(p_document uuid, p_except uuid default null) returns table (
    document_id uuid, total numeric, credited numeric, settled numeric, outstanding numeric, to_return numeric
) language plpgsql stable rows 2 as $$
#variable_conflict use_column
declare
    -- The invoice first, and then the corrections, from the first one on.
    parts uuid[];
    totals numeric[];
    received numeric[];
    unpaid numeric[];
    note record;
    part numeric;
    rest numeric;
    left_over numeric := 0.00;
begin
    with found as materialized (
        select d.id, d.document_number, d.gross, r.received, (
            -- All of its lines say the same.
            select l.corrects_after from document_lines l
            where l.company_id = current_company() and l.document_id = d.id
                and l.corrects_after is not null
            limit 1
        ) as corrects_after
        from settled_together(p_document) d, lateral (
            -- An invoice-receipt was paid when it was issued.
            select coalesce(sum(l.amount), 0.00)
                + case when d.document_number ~ '^FR ' then d.gross else 0.00 end as received
            from active_receipt_lines(d.id) l
            where l.receipt_id is distinct from p_except
        ) r
    ),
    -- Only the other corrections. The list also has notes that were cancelled afterwards.
    earlier as (
        select f.id, count(*) as others
        from found f cross join lateral unnest(f.corrects_after) as a(document_number)
            join found o on o.document_number = a.document_number
        group by f.id
    )
    select array_agg(p.id order by p.place, p.id), array_agg(p.gross order by p.place, p.id),
            array_agg(p.received order by p.place, p.id),
            array_agg(p.gross - p.received order by p.place, p.id)
        into parts, totals, received, unpaid
        from (
            select f.*, case when f.document_number ~ '^F[TR] ' then -1 else coalesce(e.others, 0) end as place
            from found f left join earlier e on e.id = f.id
        ) p;
    if parts is null then
        return;
    end if;
    for note in
        with later as materialized (
            select a.document_number, array_agg(p.place::integer) as places
            from unnest(parts) with ordinality as p(id, place)
                cross join lateral (
                    select l.corrects_after from document_lines l
                    where l.company_id = current_company() and l.document_id = p.id
                        and l.corrects_after is not null
                    limit 1
                ) l
                cross join lateral unnest(l.corrects_after) as a(document_number)
            group by a.document_number
        )
        select n.gross, coalesce(l.places, '{}') as came_after
        from active_notes(parts[1]) n left join later l on l.document_number = n.document_number
        where is_credit_note(n.document_number)
    loop
        rest := note.gross;
        for p in reverse cardinality(parts)..1 loop
            exit when rest = 0;
            if unpaid[p] > 0 and p <> all(note.came_after) then
                part := least(rest, unpaid[p]);
                unpaid[p] := unpaid[p] - part;
                rest := rest - part;
            end if;
        end loop;
        left_over := left_over + rest;
    end loop;
    return query
        select parts[p], totals[p], totals[p] - received[p] - unpaid[p] + r.to_return, received[p], unpaid[p],
            r.to_return
        from generate_subscripts(parts, 1) as p,
            lateral (select case when p = 1 then left_over else 0.00 end as to_return) r;
end $$;

create or replace function document_balance(
    p_document uuid,
    p_except uuid default null,
    out total numeric,
    out credited numeric,
    out settled numeric,
    out outstanding numeric,
    out to_return numeric
) returns setof record language plpgsql stable rows 1 as $$
begin
    return query
        select b.total, b.credited, b.settled, b.outstanding, b.to_return
        from balances_together(p_document, p_except) b where b.document_id = p_document;
end $$;

-- The last correction of a line is still the one that no other says it came after. Before, each one looked for itself in
-- the lists of all the others, for each line of the invoice.
create or replace function current_tax(
    p_invoice uuid, p_line smallint, p_except uuid,
    out vat_category text, out vat_percent numeric, out exemption_code text,
    out exemption_mention text
) language sql stable as $$
    with corrections as materialized (
        select c.document_number, (c.line).* from active_vat_corrections(p_invoice, p_except) c
        where (c.line).corrects_line = p_line
    )
    select t.vat_category, t.vat_percent, t.exemption_code, t.exemption_mention
    from (
        select 1 as priority, c.vat_category, c.vat_percent, c.exemption_code, c.exemption_mention
        from corrections c
        where c.document_number not in (
            select a.document_number from corrections later
                cross join lateral unnest(later.corrects_after) as a(document_number)
        )
        union all
        select 2, o.vat_category, o.vat_percent, o.exemption_code, o.exemption_mention
        from document_lines o
        where o.company_id = current_company() and o.document_id = p_invoice
            and o.line_number = p_line
    ) t
    order by t.priority limit 1
$$;

do $do$
declare
    body text := pg_get_functiondef('credited_so_far(uuid, uuid)'::regprocedure);
    one_by_one constant text := 'not exists (
            select from corrections later
            where later.corrects_line = c.corrects_line and c.document_number = any(later.corrects_after)
        )';
begin
    if strpos(body, one_by_one) = 0 then
        raise exception 'credited_so_far isn''t the one that this changes';
    end if;
    execute replace(body, one_by_one, '(c.corrects_line, c.document_number) not in (
            select later.corrects_line, a.document_number from corrections later
                cross join lateral unnest(later.corrects_after) as a(document_number)
        )');
end $do$;
