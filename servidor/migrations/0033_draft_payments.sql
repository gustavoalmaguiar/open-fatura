-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What was received for a sale, and what the customer withheld, while it's still a draft. An invoice-receipt takes
-- them when it's issued. The draft of any sale can have them, because whether everything was paid is the last thing
-- that someone says, and then the draft can still move from one kind of series to the other.

alter table drafts add column waives_withholding boolean not null default false;

create table draft_payments (
    company_id uuid not null,
    draft_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `PaymentMechanism` in SAF-T (Portaria n.º 302/2016, annex I, 4.1.4.20.6.1).
    mechanism text,
    -- Null for all that is left to pay.
    amount numeric check (amount > '-infinity' and amount < 'infinity'),
    -- Null for the date of the document.
    date date check (isfinite(date)),
    primary key (company_id, draft_id, line_number),
    foreign key (company_id, draft_id) references drafts on delete cascade
);

create table draft_withholdings (
    company_id uuid not null,
    draft_id uuid not null,
    line_number smallint not null check (line_number > 0),
    -- `WithholdingTaxType` in SAF-T (4.1.4.21.1).
    kind text,
    -- The law (4.1.4.21.2).
    description text,
    amount numeric check (amount > '-infinity' and amount < 'infinity'),
    primary key (company_id, draft_id, line_number),
    foreign key (company_id, draft_id) references drafts on delete cascade
);

-- The same rules as in the lines of a draft.
do $$
declare
    name text;
begin
    foreach name in array array['draft_payments', 'draft_withholdings'] loop
        execute format('alter table %I enable row level security', name);
        execute format('alter table %I force row level security', name);
        execute format(
            'create policy same_company on %I using (company_id = current_company())', name
        );
        execute format(
            'create policy needs_a_session on %I as restrictive to open_fatura_app
             using ((select session_code()) is not null)', name
        );
        execute format(
            'create policy readers_dont_add on %I as restrictive for insert to open_fatura_app
             with check ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_change on %I as restrictive for update to open_fatura_app
             using ((select may_write()))', name
        );
        execute format(
            'create policy readers_dont_delete on %I as restrictive for delete to open_fatura_app
             using ((select may_write()))', name
        );
        execute format('grant select, insert, update, delete on %I to open_fatura_app', name);
    end loop;
end $$;

-- `Paid` in the application, which leaves it out of the fingerprint if there is nothing.
create function draft_paid_json(p_draft uuid, p_waives boolean) returns jsonb language sql stable
    return (
        select jsonb_build_object(
            'payments', payments,
            'withholdings', withholdings,
            'waives_withholding', p_waives
        )
        from (
            select coalesce(jsonb_agg(
                jsonb_build_object(
                    'mechanism', p.mechanism,
                    'amount', p.amount::text,
                    'date', p.date
                )
                order by p.line_number
            ), '[]') as payments
            from draft_payments p
            where p.company_id = current_company() and p.draft_id = p_draft
        ) p, (
            select coalesce(jsonb_agg(
                jsonb_build_object(
                    'kind', w.kind,
                    'description', w.description,
                    'amount', w.amount::text
                )
                order by w.line_number
            ), '[]') as withholdings
            from draft_withholdings w
            where w.company_id = current_company() and w.draft_id = p_draft
        ) w
    );

-- The same as before, with what was paid.
create or replace function shown_draft_json(p_draft uuid) returns jsonb language sql stable
    return (
        select draft_json(d.id) || jsonb_build_object(
            'customer_missing',
                customer_is_missing(d.customer_id, d.final_consumer, d.corrects_document_id),
            -- The local day, as in `lock_series`. Whoever reviews a draft without a date just before
            -- midnight and issues it just after has to see it again.
            'today', case when d.date is null then (
                select to_char(statement_timestamp() at time zone c.time_zone, 'YYYY-MM-DD')
                from companies c where c.id = current_company()
            ) end,
            'paid', draft_paid_json(d.id, d.waives_withholding)
        )
        from drafts d
        where d.company_id = current_company() and d.id = p_draft
    );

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
                            'corrects_vat', l.corrects_vat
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

-- The list of people reads who came in and who invited them. The log has an entry for each PDF, so without this it goes
-- through all of the ones of the company.
create index audit_log_people on audit_log (company_id)
    where action in ('joined the company', 'invited a person');
