-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The price and the VAT that a line with a product usually has. They only fill in what someone is about to write:
-- no document reads them, so they can always change, also after the first document has locked the description
-- (Despacho n.º 8632/2014, 3.3.5).
alter table products
    -- Without VAT. Below infinity also leaves out NaN.
    add column usual_price numeric check (usual_price >= 0 and usual_price < 'infinity'),
    -- Never the percentage, which depends on the day and on the region.
    add column usual_vat_category text
        check (usual_vat_category in ('ISE', 'RED', 'INT', 'NOR', 'NS')),
    add column usual_exemption_code text,
    -- When someone last changed each of the two. Null if nobody did, also after someone fills in what was empty:
    -- that says nothing about what each customer pays. A price that goes up has nothing to do with a customer whose
    -- invoices have no VAT, so they don't share it.
    add column usual_price_since timestamptz,
    add column usual_vat_since timestamptz,
    -- The price that went away because the unit changed. Null once there is another.
    add column dropped_price numeric,
    add constraint usual_vat_says_why check (
        (usual_exemption_code is not null) = coalesce(usual_vat_category in ('ISE', 'NS'), false)
    );
grant insert (usual_price, usual_vat_category, usual_exemption_code),
    update (usual_price, usual_vat_category, usual_exemption_code)
    on products to open_fatura_app;

-- The application can't write when it was. Saving the same again isn't a change. The price of an hour isn't the one
-- of a day, so it goes away with the unit, unless whoever changes it writes another price.
create function follow_usual_terms() returns trigger language plpgsql as $$
declare
    before products;
begin
    if tg_op = 'UPDATE' then
        before := old;
        if new.unit <> old.unit and new.usual_price = old.usual_price then
            new.dropped_price := old.usual_price;
            new.usual_price := null;
        end if;
    end if;
    if new.usual_price is not null then
        new.dropped_price := null;
    end if;
    new.usual_price_since := case
        when before.usual_price is not null and new.usual_price is distinct from before.usual_price
        then clock_timestamp() else before.usual_price_since end;
    new.usual_vat_since := case
        when before.usual_vat_category is not null
            and (new.usual_vat_category, new.usual_exemption_code)
                is distinct from (before.usual_vat_category, before.usual_exemption_code)
        then clock_timestamp() else before.usual_vat_since end;
    return new;
end $$;
create trigger follows_usual_terms before insert or update on products
    for each row execute function follow_usual_terms();

-- The last sale of a product to a customer that still stands: not the ones that were cancelled, and not the ones
-- with nothing left. A note may have corrected its VAT, and then this is the one that the line should have had, and
-- `vat_since` is when the note was issued.
--
-- With `p_with_price`, also not the ones whose price is no guide for the next one: what a note corrected, and what
-- was given for free. Without it, what was given for free only counts if its VAT says something about the next sale:
-- a rate, or one of the reasons in `p_customer_reasons`. Any other can be there just because it was free.
--
-- Only the newest documents of the customer are looked at, up to 200 of them and some thousands of lines, so that
-- one with many or with long ones takes about as long as the others.
create function last_sale(
    p_product uuid, p_customer uuid, p_with_price boolean, p_customer_reasons text[]
) returns table (
    document_id uuid, document_number text, document_date date, saved_at timestamptz,
    vat_since timestamptz, quantity numeric,
    unit text, unit_price numeric, discount_percent numeric, tax_region text, vat_category text,
    vat_percent numeric, exemption_code text
) language sql stable as $$
    select d.id, d.document_number, d.date, d.saved_at,
        greatest(d.saved_at, (
            select max(n.saved_at) from active_notes(d.id) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where c.corrects_line = l.line_number and c.charged_vat_percent is not null
        )),
        l.quantity, l.unit, l.unit_price, l.discount_percent, l.tax_region, t.vat_category,
        t.vat_percent, t.exemption_code
    from (
        select r.*, sum(m.lines) over (
            order by r.saved_at desc, r.series_id desc, r.number desc
            rows between unbounded preceding and 1 preceding
        ) as lines_before
        from (
            select n.id, n.document_number, n.date, n.saved_at, n.series_id, n.number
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
    order by d.saved_at desc, d.series_id desc, d.number desc limit 1
$$;
