-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What the notes took of a line of an invoice, and the VAT that it has now. Whoever writes a note asks both for every line,
-- and each answer read all of the lines of all of the notes. With 1000 lines, a note took seconds. Now each one only reads
-- what corrects its own line. The answers are the same.

create index document_lines_of_corrected_line on document_lines
    (company_id, corrects_document_id, corrects_line) where corrects_document_id is not null;
-- The new one starts in the same way.
drop index document_lines_corrections;

-- What corrects a line of an invoice, in the notes that still count and aren't this one.
create function corrections_of_line(p_invoice uuid, p_line smallint, p_except uuid)
    returns table (document_number text, line document_lines) language sql stable as $$
    select n.document_number, l
    from document_lines l
        join documents n on n.company_id = current_company() and n.id = l.document_id
    where l.company_id = current_company() and l.corrects_document_id = p_invoice
        and l.corrects_line = p_line and n.id is distinct from p_except
        and not exists (
            select from cancellations c
            where c.company_id = current_company() and c.document_id = n.id
        )
$$;

create or replace function credited_line(
    p_invoice uuid, p_line smallint, p_except uuid, out returned numeric, out net numeric
) language sql stable as $$
    select coalesce(sum((c.line).quantity) filter (where (c.line).units_returned), 0),
        coalesce(sum(line_net(c.line)), 0)
    from corrections_of_line(p_invoice, p_line, p_except) c
    where is_credit_note(c.document_number)
$$;

create or replace function current_tax(
    p_invoice uuid, p_line smallint, p_except uuid,
    out vat_category text, out vat_percent numeric, out exemption_code text,
    out exemption_mention text
) language sql stable as $$
    with corrections as materialized (
        select c.document_number, (c.line).* from corrections_of_line(p_invoice, p_line, p_except) c
        where (c.line).charged_vat_percent is not null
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
