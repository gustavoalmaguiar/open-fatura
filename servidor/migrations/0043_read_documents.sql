-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A document as the application reads it, in a way that Postgres can plan only once for many of them.
--
-- It never puts the text of a function that gives one value inside of a query, if that text has queries of its own. So
-- it started the three of `document_json` again for each document, and that was most of the time that it takes to check
-- a company or to export it. The one of a function that gives rows, it does.
--
-- Ask for it as `(select document from document_read(d))`, and not in the `from`: there, Postgres may make every
-- document before it gives the first one (`Rows` in servidor/src/rows.rs).

-- What `document_json` had in 0034, without a change. The hash of each document comes from this.
create function document_read(d documents) returns table (document jsonb) language sql stable
begin atomic
    select to_jsonb(d) || jsonb_build_object(
            'saved_at', epoch(d.saved_at),
            'net', d.net::text,
            'vat', d.vat::text,
            'gross', d.gross::text,
            'content_hash', encode(d.content_hash, 'hex'),
            'lines', (
                select coalesce(jsonb_agg(
                    to_jsonb(l) || jsonb_build_object(
                        'quantity', l.quantity::text,
                        'unit_price', l.unit_price::text,
                        'discount_percent', l.discount_percent::text,
                        'vat_percent', l.vat_percent::text,
                        'charged_vat_percent', l.charged_vat_percent::text,
                        'vat_base', l.vat_base::text,
                        'charged_vat', l.charged_vat::text,
                        'due_vat', l.due_vat::text
                    )
                    order by l.line_number
                ), '[]')
                from document_lines l
                where l.company_id = current_company() and l.document_id = d.id
            ),
            'payments', (
                select coalesce(jsonb_agg(
                    jsonb_build_object('mechanism', p.mechanism, 'amount', p.amount::text, 'date', p.date)
                    order by p.line_number
                ), '[]')
                from document_payments p
                where p.company_id = current_company() and p.document_id = d.id
            ),
            'withholdings', (
                select coalesce(jsonb_agg(
                    jsonb_build_object('kind', w.kind, 'description', w.description,
                        'amount', w.amount::text)
                    order by w.line_number
                ), '[]')
                from document_withholdings w
                where w.company_id = current_company() and w.document_id = d.id
            )
        );
end;

-- The same text, for whoever reads only one. There is only one place to write it.
create or replace function document_json(d documents) returns jsonb language sql stable
    return (select document from document_read(d));
