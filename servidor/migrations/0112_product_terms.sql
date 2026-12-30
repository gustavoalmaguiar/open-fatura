-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The VAT and the price that a product has now: what its record says or, if it says nothing, the ones of its last sale. Nobody
-- has to fill in a record to sell, so many are empty, and whoever reviews the rates has to find those products too.

-- The first is for the sales of the products of a page. The second lets the question of January find something that was
-- taxed before a day, or that nothing was, without reading every sale. It also has the notes, which can correct the rate.
create index document_lines_of_product on document_lines (company_id, product_id) where corrects_line is null;
create index document_lines_taxed on document_lines (company_id, tax_point_date)
    where vat_category in ('RED', 'INT', 'NOR');

-- What was sold and still stands, in any document: not what was cancelled, and not what has nothing left. As in
-- `last_sale`, the VAT is the one that a note may have corrected, a price that a note corrected is no guide, and what was
-- recovered or issued again was sold when it was sold the first time.
--
-- Almost no line has a note, and asking what is left of each one takes long. So the two are apart.
create function standing_sales() returns table (
    product_id uuid, document_id uuid, line_number smallint, tax_point_date date, unit text, unit_price numeric,
    discount_percent numeric, tax_region text, vat_category text, vat_percent numeric, exemption_code text,
    price_was_corrected boolean, sold_at timestamptz, saved_at timestamptz, series_id uuid, number bigint, date date
) language sql stable as $$
    select s.product_id, s.document_id, s.line_number, s.tax_point_date, s.unit, s.unit_price, s.discount_percent,
        s.tax_region, s.vat_category, s.vat_percent, s.exemption_code,
        s.price_was_corrected or (d.replaces_document_id is not null and exists (
            select from replaced_by_this(d.id) b
                cross join lateral active_notes(b.invoice) n
                join document_lines c on c.company_id = current_company() and c.document_id = n.id
            where n.id <> all(b.undone) and c.product_id = s.product_id
                and not c.units_returned and c.charged_vat_percent is null
        )),
        case when d.replaces_document_id is null and d.recovers_number is null then d.saved_at else least(
            d.saved_at,
            case when d.recovers_number is not null then d.date::timestamp at time zone (
                select z.time_zone from companies z where z.id = current_company()
            ) end,
            (select min(b.saved_at) from replaced_by_this(d.id) b)
        ) end, d.saved_at, d.series_id, d.number, d.date
    from (
        select l.product_id, l.document_id, l.line_number, l.tax_point_date, l.unit, l.unit_price,
            l.discount_percent, l.tax_region, l.vat_category, l.vat_percent, l.exemption_code, false
        from document_lines l
        where l.company_id = current_company() and l.corrects_line is null and not exists (
            select from document_lines n
            where n.company_id = current_company() and n.corrects_document_id = l.document_id
                and n.corrects_line = l.line_number
        )
        union all
        select l.product_id, l.document_id, l.line_number, l.tax_point_date, l.unit, l.unit_price,
            l.discount_percent, l.tax_region, t.vat_category, t.vat_percent, t.exemption_code, exists (
                select from corrections_of_line(l.document_id, l.line_number, null) c
                where not (c.line).units_returned and (c.line).charged_vat_percent is null
            )
        from (
            select distinct n.corrects_document_id, n.corrects_line from document_lines n
            where n.company_id = current_company() and n.corrects_document_id is not null
        ) c
            join document_lines l on l.company_id = current_company()
                and l.document_id = c.corrects_document_id and l.line_number = c.corrects_line
            cross join lateral current_tax(l.document_id, l.line_number, null) t
        where l.corrects_line is null
            and (credited_line(l.document_id, l.line_number, null)).returned < l.quantity
    ) s (product_id, document_id, line_number, tax_point_date, unit, unit_price, discount_percent, tax_region,
        vat_category, vat_percent, exemption_code, price_was_corrected)
        join documents d on d.company_id = current_company() and d.id = s.document_id
    where not exists (
        select from cancellations c
        where c.company_id = current_company() and c.document_id = s.document_id
    )
$$;

-- The VAT of these products, or of all of them if it's null, and the day of the sale that says it. Without a category,
-- nobody knows it.
--
-- It's about the product and not about a customer. So what was sold without VAT because of who bought it, which are the
-- reasons in `p_customer_reasons`, says nothing, and neither does the rate of another country. What was given for free only
-- counts with a rate: it can have a reason just because it was free.
create function vat_of_products(p_products uuid[], p_customer_reasons text[]) returns table (
    product_id uuid, vat_category text, sold_on date
) language sql stable as $$
    select p.id, coalesce(p.usual_vat_category, last.vat_category),
        case when p.usual_vat_category is null then last.date end
    from products p
        left join (
            select distinct on (s.product_id) s.product_id, s.vat_category, s.date
            from standing_sales() s
            where (p_products is null or s.product_id = any(p_products))
                and s.tax_region in ('PT', 'PT-AC', 'PT-MA')
                and ((s.unit_price > 0 and s.discount_percent < 100) or s.vat_percent > 0)
                and (s.exemption_code is null or s.exemption_code <> all(p_customer_reasons))
            order by s.product_id, s.sold_at desc, s.saved_at desc, s.series_id desc, s.number desc, s.line_number
        ) last on last.product_id = p.id
    where p.company_id = current_company() and (p_products is null or p.id = any(p_products))
$$;

-- The same for the price, without VAT and before the discount. The last sale may have been in another unit, and then its
-- price isn't the one of this.
create function price_of_products(p_products uuid[]) returns table (
    product_id uuid, unit_price numeric, sold_on date
) language sql stable as $$
    select p.id, coalesce(p.usual_price, last.unit_price), case when p.usual_price is null then last.date end
    from products p
        left join (
            select distinct on (s.product_id) s.product_id, s.unit, s.unit_price, s.date
            from standing_sales() s
            where s.product_id = any(p_products) and s.unit_price > 0 and s.discount_percent < 100
                and not s.price_was_corrected
            order by s.product_id, s.sold_at desc, s.saved_at desc, s.series_id desc, s.number desc, s.line_number
        ) last on last.product_id = p.id and last.unit = p.unit
    where p.company_id = current_company() and p.id = any(p_products)
$$;

-- The same as before, and also if something was sold with one of these rates before the year started, and its record still
-- doesn't say which one it has. The day is the one that decides the rate.
create or replace function vat_rates_to_review(p_now timestamptz) returns integer language sql stable
    return (
        select this.year
        from companies c
            cross join lateral (
                select extract(year from p_now at time zone c.time_zone)::integer as year
            ) as this
        where c.id = current_company() and not exists (
            select from audit_log
            where company_id = current_company() and action = 'reviewed the VAT rates'
                and details ->> 'year' = this.year::text
        ) and (exists (
            select from products
            where company_id = current_company() and usual_vat_category in ('RED', 'INT', 'NOR')
                and added_at < make_timestamptz(this.year, 1, 1, 0, 0, 0, c.time_zone)
        ) or (
            -- Whoever never sold with VAT, or only this year, gets the answer here.
            (
                select min(tax_point_date) from document_lines
                where company_id = current_company() and vat_category in ('RED', 'INT', 'NOR')
            ) < make_date(this.year, 1, 1) and exists (
                select from document_lines l
                    join products p on p.company_id = current_company() and p.id = l.product_id
                    -- One at a time, because the first one is usually enough.
                    cross join lateral (
                        select from standing_sales() s
                        where s.document_id = coalesce(l.corrects_document_id, l.document_id)
                            and s.line_number = coalesce(l.corrects_line, l.line_number)
                            and s.tax_region in ('PT', 'PT-AC', 'PT-MA')
                            and s.vat_category in ('RED', 'INT', 'NOR')
                        limit 1
                    ) s
                where l.company_id = current_company() and l.vat_category in ('RED', 'INT', 'NOR')
                    and l.tax_point_date < make_date(this.year, 1, 1) and p.usual_vat_category is null
            )
        )) and not exists (
            select from integrity_failures
            where company_id = current_company() and closed_at is null
        )
    );
