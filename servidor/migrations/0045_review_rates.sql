-- SPDX-License-Identifier: AGPL-3.0-or-later
-- In January the State Budget can move products from one rate of VAT to another, and the record of a product keeps the one
-- of before. The program knows the rates that exist, and not which product has each one, so once a year it asks someone
-- to look. It's only about the records: nothing here is asked when issuing.

-- When someone added the record. The application can't write it. Nobody knows when the ones that were already there came,
-- so they have the time of this migration, or the end of 2026 if it's earlier: the first January that anyone is asked
-- about is the one of 2027, whether they update before it or after. As a default it changes no revision, and nobody who
-- has a record open loses what they are writing.
alter table products add column added_at timestamptz not null default least(now(), '2026-12-31 12:00Z'::timestamptz);
alter table products alter column added_at set default clock_timestamp();
comment on column products.added_at is
    'Only for vat_rates_to_review. In the records from before 0045 it isn''t when anyone added them, and no screen, file or '
    'document can say that it is';

create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt', 'confirmed a draft from a copy',
        'confirmed the totals of a duplicate', 'confirmed a series that the copy doesn''t know',
        'confirmed an invoice-receipt after the day of the payment',
        'confirmed that an invoice wasn''t the one that was paid', 'confirmed a repeated payment',
        'reviewed the VAT rates',
        'confirmed cash in a large sale'
    );

-- Only who can correct the records. If an accountant said it, the administrator would never hear of it. It says why, as
-- `current_admin` does, for whoever loses the role after the application looked at it.
create function may_review_rates() returns boolean language plpgsql stable as $$
begin
    if (current_session()).role is distinct from 'admin' then
        raise exception 'only an administrator can do this'
            using errcode = 'insufficient_privilege', constraint = 'needs_an_administrator';
    end if;
    return true;
end $$;
create policy only_an_administrator_reviews on audit_log as restrictive for insert to open_fatura_app
    with check (case when action = 'reviewed the VAT rates' then (select may_review_rates()) else true end);

-- Once for each year, also if two of them say it at the same time.
create unique index audit_log_rates on audit_log (company_id, (details ->> 'year'))
    where action = 'reviewed the VAT rates';

-- The year whose rates nobody reviewed yet, if any record from before it started has one of them. In the time of the
-- company, where January can start an hour later. Whoever only sells without VAT has nothing to look at, and a company
-- that is stopped has something else to solve first.
create function vat_rates_to_review(p_now timestamptz) returns integer language sql stable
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
        ) and exists (
            select from products
            where company_id = current_company() and usual_vat_category in ('RED', 'INT', 'NOR')
                and added_at < make_timestamptz(this.year, 1, 1, 0, 0, 0, c.time_zone)
        ) and not exists (
            select from integrity_failures
            where company_id = current_company() and closed_at is null
        )
    );
