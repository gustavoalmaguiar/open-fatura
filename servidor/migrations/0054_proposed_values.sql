-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which values of a line of a draft the program filled in, and for which customer. They may be wrong for any other one,
-- and a draft can get another customer long after they were filled in.

create type proposed_values as (
    -- Null for nobody in particular, as with a final consumer.
    customer_id uuid,
    price boolean,
    -- The region, the category, the rate and the reason for not having any.
    vat boolean,
    discount boolean
);

-- One with only nulls also `is null`, but not when it's compared with one. Only then it isn't there at all.
create function proposal_is_whole(p_proposed proposed_values) returns boolean language sql immutable
    return p_proposed is not distinct from null
        or num_nulls((p_proposed).price, (p_proposed).vat, (p_proposed).discount) = 0;

alter table draft_lines
    -- Null if a person wrote them, or if nobody knows, as in the lines from before this.
    add column proposed proposed_values,
    add constraint proposed_is_whole check (proposal_is_whole(proposed)),
    -- The customer of the one above, because a foreign key only looks at whole columns. Written with it, and not worked
    -- out by the table, so that a row can still be copied whole.
    add column proposed_customer_id uuid,
    add constraint proposed_to_the_same_customer
        check (proposed_customer_id is not distinct from (proposed).customer_id),
    add constraint proposed_to_a_customer
        foreign key (company_id, proposed_customer_id) references customers;

-- The same as before, with what was proposed. `draft_json` already takes every column of the line.
create or replace function saved_draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'id', d.id,
            'revision', d.revision,
            'created_by', case when d.created_by is not null then
                jsonb_build_object('kind', d.created_by_kind, 'name', d.created_by) end,
            'changed_by', case when d.changed_by is not null then
                jsonb_build_object('kind', d.changed_by_kind, 'name', d.changed_by) end,
            'changed_at', epoch(d.changed_at),
            'content', jsonb_build_object(
                'series_id', d.series_id,
                'date', d.date,
                'customer', case
                    when d.customer_id is not null then jsonb_build_object('record', d.customer_id)
                    when d.final_consumer then to_jsonb('final_consumer'::text)
                    else to_jsonb('missing'::text)
                end,
                'corrects', case when d.corrects_document_id is not null then jsonb_build_object(
                    'invoice_id', d.corrects_document_id,
                    'reason', d.correction_reason,
                    'price_without_vat', d.price_without_vat
                ) end,
                'paid', draft_paid_json(d.id, d.waives_withholding),
                'lines', (
                    select coalesce(jsonb_agg(
                        jsonb_build_object(
                            'product_id', l.product_id,
                            'description', l.description,
                            'quantity', l.quantity::text,
                            'unit_price', l.unit_price::text,
                            'discount_percent', l.discount_percent::text,
                            'tax_region', l.tax_region,
                            'vat_category', l.vat_category,
                            'vat_percent', l.vat_percent::text,
                            'exemption_code', l.exemption_code,
                            'tax_point_date', l.tax_point_date,
                            'corrects_line', l.corrects_line,
                            'units_returned', l.units_returned,
                            'corrects_vat', l.corrects_vat,
                            'proposed', l.proposed
                        )
                        order by l.line_number
                    ), '[]')
                    from draft_lines l
                    where l.company_id = current_company() and l.draft_id = d.id
                )
            )
        )
        from drafts d
        where d.company_id = current_company() and d.id = p_draft
    );

create or replace function tables_version() returns bigint language sql immutable as 'select 54::bigint';
