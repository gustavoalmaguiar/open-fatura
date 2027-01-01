-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The VAT and the price that a product has now: what its record says or, if it says nothing, the ones of its last sale. Nobody
-- has to fill in a record to sell, so many are empty, and whoever reviews the rates has to find those products too.

-- The first is for the sales of the products of a page. The second lets the question of January see if a product was taxed
-- before a day, and which ones ever were, without reading every sale.
create index document_lines_of_product on document_lines (company_id, product_id) where corrects_line is null;
create index document_lines_taxed on document_lines (company_id, product_id, tax_point_date) include (document_id)
    where corrects_line is null and vat_category in ('RED', 'INT', 'NOR') and tax_region in ('PT', 'PT-AC', 'PT-MA');

-- What was sold and still stands, in any document: not what was cancelled, and not what has nothing left. As in
-- `last_sale`, the VAT is the one that a note may have corrected, a price that a note corrected is no guide, and what was
-- recovered or issued again was sold when it was sold the first time.
--
-- `last_sale` asks what the notes did to each line, one at a time. Here all the notes are read once, or a company that
-- credits many sales would wait. Only the lines whose VAT was corrected ask, because there the order of the notes counts.
-- `p_documents` leaves out all the other documents, unless it's null.
create function standing_sales(p_documents uuid[]) returns table (
    product_id uuid, document_id uuid, line_number smallint, tax_point_date date, unit text, unit_price numeric,
    discount_percent numeric, tax_region text, vat_category text, vat_percent numeric, exemption_code text,
    price_was_corrected boolean, sold_at timestamptz, saved_at timestamptz, series_id uuid, number bigint, date date
) language sql stable as $$
    select l.product_id, l.document_id, l.line_number, l.tax_point_date, l.unit, l.unit_price, l.discount_percent,
        l.tax_region,
        case when n.has_vat then (select t.vat_category from current_tax(l.document_id, l.line_number, null) t)
            else l.vat_category end,
        case when n.has_vat then (select t.vat_percent from current_tax(l.document_id, l.line_number, null) t)
            else l.vat_percent end,
        case when n.has_vat then (select t.exemption_code from current_tax(l.document_id, l.line_number, null) t)
            else l.exemption_code end,
        coalesce(n.has_price, false) or (d.replaces_document_id is not null and exists (
            select from replaced_by_this(d.id) b
                cross join lateral active_notes(b.invoice) a
                join document_lines c on c.company_id = current_company() and c.document_id = a.id
            where a.id <> all(b.undone) and c.product_id = l.product_id
                and not c.units_returned and c.charged_vat_percent is null
        )),
        case when d.replaces_document_id is null and d.recovers_number is null then d.saved_at else least(
            d.saved_at,
            case when d.recovers_number is not null then d.date::timestamp at time zone (
                select z.time_zone from companies z where z.id = current_company()
            ) end,
            (select min(b.saved_at) from replaced_by_this(d.id) b)
        ) end, d.saved_at, d.series_id, d.number, d.date
    from document_lines l
        join documents d on d.company_id = current_company() and d.id = l.document_id
            and (p_documents is null or d.id = any(p_documents))
        left join (
            select c.corrects_document_id, c.corrects_line,
                sum(c.quantity) filter (where c.units_returned and is_credit_note(a.document_number)) as returned,
                bool_or(not c.units_returned and c.charged_vat_percent is null) as has_price,
                bool_or(c.charged_vat_percent is not null) as has_vat
            from document_lines c
                join documents a on a.company_id = current_company() and a.id = c.document_id
            where c.company_id = current_company() and c.corrects_document_id is not null
                and (p_documents is null or c.corrects_document_id = any(p_documents))
                and not exists (
                    select from cancellations x
                    where x.company_id = current_company() and x.document_id = a.id
                )
            group by c.corrects_document_id, c.corrects_line
        ) n on n.corrects_document_id = l.document_id and n.corrects_line = l.line_number
    where l.company_id = current_company() and l.corrects_line is null
        and (p_documents is null or l.document_id = any(p_documents))
        and coalesce(n.returned, 0) < l.quantity
        and not exists (
            select from cancellations x
            where x.company_id = current_company() and x.document_id = l.document_id
        )
$$;

-- The sales of these products that could say their VAT, or of all of them if it's null, and only in some documents if
-- `p_documents` says which.
--
-- It's about the product and not about a customer. So what was sold without VAT because of who bought it, which are the
-- reasons in `p_customer_reasons`, says nothing, and neither does the rate of another country: `says` is which of the two
-- it was. What was given for free only counts with a rate, because it can have a reason just because it was free.
create function vat_sales(p_products uuid[], p_documents uuid[], p_customer_reasons text[]) returns table (
    product_id uuid, says text, vat_category text, exemption_code text, sold_on date, sold_at timestamptz,
    saved_at timestamptz, series_id uuid, number bigint, line_number smallint
) language sql stable as $$
    select s.product_id, case when s.tax_region not in ('PT', 'PT-AC', 'PT-MA') then 'abroad'
            when s.exemption_code = any(p_customer_reasons) then 'buyer' else 'last_sale' end,
        s.vat_category, s.exemption_code, s.date, s.sold_at, s.saved_at, s.series_id, s.number, s.line_number
    from standing_sales(p_documents) s
    where (p_products is null or s.product_id = any(p_products))
        and ((s.unit_price > 0 and s.discount_percent < 100) or s.vat_percent > 0)
$$;

-- The last one of each product. One that says nothing is only there if there is no other.
create function last_vat_sales(p_products uuid[], p_documents uuid[], p_customer_reasons text[]) returns table (
    product_id uuid, says text, vat_category text, exemption_code text, sold_on date, sold_at timestamptz
) language sql stable as $$
    select distinct on (s.product_id) s.product_id, s.says, s.vat_category, s.exemption_code, s.sold_on, s.sold_at
    from vat_sales(p_products, p_documents, p_customer_reasons) s
    order by s.product_id, s.says = 'last_sale' desc, s.sold_at desc, s.saved_at desc, s.series_id desc,
        s.number desc, s.line_number
$$;

-- The same for the price. A price is one whoever bought it.
create function last_price_sales(p_products uuid[], p_documents uuid[]) returns table (
    product_id uuid, unit text, unit_price numeric, sold_on date, sold_at timestamptz
) language sql stable as $$
    select distinct on (s.product_id) s.product_id, s.unit, s.unit_price, s.date, s.sold_at
    from standing_sales(p_documents) s
    where s.product_id = any(p_products) and s.unit_price > 0 and s.discount_percent < 100
        and not s.price_was_corrected
    order by s.product_id, s.sold_at desc, s.saved_at desc, s.series_id desc, s.number desc, s.line_number
$$;

-- The newest documents, and since when they are. What is sold every day has its last sale here, and nobody has to read the
-- others: no sale in an older document can be newer than `since`. Without older ones, any sale here is.
create function newest_documents(out documents uuid[], out since timestamptz) language sql stable as $$
    select array_agg(n.id), case when count(*) < 300 then '-infinity' else min(n.saved_at) end from (
        select d.id, d.saved_at from documents d where d.company_id = current_company()
        order by d.saved_at desc, d.series_id desc, d.number desc limit 300
    ) n
$$;

-- The next ones ask for some products or for all of them, and Postgres has to plan each time for the ones that it is. After
-- five times in a connection it kept a plan for any number of them, and a count of 20 thousand took 10 seconds.

-- The VAT that these products have now, or all of them if it's null: the one of the record or, if it has none, the one of
-- the last sale. `source` says which of them, or why nobody knows it. It's null if the product was never sold.
create function vat_of_products(p_products uuid[], p_customer_reasons text[]) returns table (
    product_id uuid, vat_category text, source text, sold_on date
) language plpgsql stable
    set search_path = public, pg_temp set plan_cache_mode = force_custom_plan as $$
declare
    newest record;
    recent uuid[] := '{}';
    rest uuid[];
begin
    -- The sales of whoever has it in the record don't matter.
    if p_products is not null then
        rest := array(
            select p.id from products p
            where p.company_id = current_company() and p.id = any(p_products) and p.usual_vat_category is null
        );
    elsif not exists (
        select from products p
        where p.company_id = current_company() and p.usual_vat_category is null and p.has_documents
    ) then
        rest := '{}';
    end if;
    newest := newest_documents();
    if rest <> '{}' then
        recent := array(
            select s.product_id from last_vat_sales(rest, newest.documents, p_customer_reasons) s
            where s.says = 'last_sale' and s.sold_at > newest.since
        );
        rest := array(select i from unnest(rest) i where i <> all(recent));
    end if;
    return query select p.id, case when p.usual_vat_category is not null then p.usual_vat_category
                when s.says = 'last_sale' then s.vat_category end,
            case when p.usual_vat_category is null then s.says else 'record' end,
            case when p.usual_vat_category is null then s.sold_on end
        from products p left join (
            select * from last_vat_sales(recent, newest.documents, p_customer_reasons)
            union all select * from last_vat_sales(rest, null, p_customer_reasons)
        ) s on s.product_id = p.id
        where p.company_id = current_company() and (p_products is null or p.id = any(p_products));
end $$;

-- The same for the price, without VAT and before the discount. The last sale may have been in another unit, and then its
-- price isn't the one of this.
create function price_of_products(p_products uuid[]) returns table (
    product_id uuid, unit_price numeric, sold_on date
) language plpgsql stable
    set search_path = public, pg_temp set plan_cache_mode = force_custom_plan as $$
declare
    newest record := newest_documents();
    recent uuid[];
    rest uuid[];
begin
    rest := array(
        select p.id from products p
        where p.company_id = current_company() and p.id = any(p_products) and p.usual_price is null
    );
    recent := array(
        select s.product_id from last_price_sales(rest, newest.documents) s where s.sold_at > newest.since
    );
    rest := array(select i from unnest(rest) i where i <> all(recent));
    return query select p.id, coalesce(p.usual_price, s.unit_price), case when p.usual_price is null then s.sold_on end
        from products p left join (
            select * from last_price_sales(recent, newest.documents) union all select * from last_price_sales(rest, null)
        ) s on s.product_id = p.id and s.unit = p.unit
        where p.company_id = current_company() and p.id = any(p_products);
end $$;

-- The reasons for not having VAT that say something about who buys. A test compares them with the ones of the engine.
create function reasons_of_customers() returns text[] language sql immutable
    return array[
        'M05', 'M16', 'M30', 'M31', 'M32', 'M33', 'M34', 'M35', 'M40', 'M41', 'M42', 'M43', 'M44', 'M46'
    ];

-- The sales of each product with a rate before a day, whatever their notes did. The day of a line is the one of the
-- operation or of the payment, and says when it was sold. It isn't always the one that decides the rate.
create function taxed_before(p_day date) returns table (product_id uuid, document_id uuid) language sql stable as $$
    select l.product_id, l.document_id from document_lines l
    where l.company_id = current_company() and l.corrects_line is null
        and l.vat_category in ('RED', 'INT', 'NOR') and l.tax_region in ('PT', 'PT-AC', 'PT-MA')
        and l.tax_point_date < p_day and not exists (
            select from cancellations x
            where x.company_id = current_company() and x.document_id = l.document_id
        )
$$;

-- The same as before, and also if something was sold with one of these rates before the year started, and still is sold
-- with one: its record doesn't say which it has, and its last sale does.
--
-- Whoever now sells without VAT under article 53 has nothing to look at, whatever they sold before. It's about everything
-- that the company sells, so its last sale says it.
--
-- Every page of the application asks this. So the fast questions come first, and most companies stop at one of them.
create or replace function vat_rates_to_review(p_now timestamptz) returns integer language plpgsql stable
    set search_path = public, pg_temp set plan_cache_mode = force_custom_plan as $$
declare
    zone text := (select c.time_zone from companies c where c.id = current_company());
    this_year integer := extract(year from p_now at time zone zone);
    its_start date := make_date(this_year, 1, 1);
    newest record;
    last_sale record;
    recent uuid[];
    rest uuid[];
begin
    if zone is null or exists (
        select from audit_log
        where company_id = current_company() and action = 'reviewed the VAT rates'
            and details ->> 'year' = this_year::text
    ) or exists (
        select from integrity_failures
        where company_id = current_company() and closed_at is null
    ) then
        return null;
    end if;
    newest := newest_documents();
    -- Its time comes after finding it. As a condition, Postgres expected one sale after `since`, and took ten times longer.
    select s.exemption_code, s.sold_at into last_sale from standing_sales(newest.documents) s
        order by s.sold_at desc, s.saved_at desc, s.series_id desc, s.number desc, s.line_number limit 1;
    if last_sale.exemption_code = 'M10' and last_sale.sold_at > newest.since then
        return null;
    end if;
    if exists (
        select from products
        where company_id = current_company() and usual_vat_category in ('RED', 'INT', 'NOR')
            and added_at < make_timestamptz(this_year, 1, 1, 0, 0, 0, zone)
    ) then
        return this_year;
    end if;
    -- What is sold now nearly always says it.
    recent := array(
        select s.product_id from last_vat_sales(null, newest.documents, reasons_of_customers()) s
        where s.sold_at > newest.since and s.says = 'last_sale' and s.vat_category in ('RED', 'INT', 'NOR')
    );
    if exists (
        select from products p
            -- One is enough, and one of these can have thousands.
            cross join lateral (select from taxed_before(its_start) b where b.product_id = p.id limit 1) b
        where p.company_id = current_company() and p.id = any(recent) and p.usual_vat_category is null
    ) then
        return this_year;
    end if;
    -- If not, only the products that ever had one: whoever sells nearly everything without VAT has few of them.
    rest := array(
        select p.id from products p
        where p.company_id = current_company() and p.usual_vat_category is null
            and p.id in (select b.product_id from taxed_before(its_start) b)
    );
    if exists (
        select from last_vat_sales(rest, null, reasons_of_customers()) s
        where s.says = 'last_sale' and s.vat_category in ('RED', 'INT', 'NOR')
    ) then
        return this_year;
    end if;
    return null;
end $$;

create or replace function tables_version() returns bigint language sql immutable as 'select 56::bigint';
