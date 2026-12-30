-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Nobody may pay or receive 3000 euros or more in cash in the same sale (Lei Geral Tributária, article 63-E(1) and (4)).
-- The program only warns, so what is here is how much a sale is, and that someone confirmed it.

-- What a sale is worth now: the invoice, with all of the notes that still count, and with what the customer withheld, which
-- is also of the sale. It reads all of the notes, so whoever has several of them asks it only for their invoice. Null if
-- there is no such document.
create function sale_total(p_invoice uuid) returns numeric language sql stable as $$
    select d.gross + coalesce((
        select sum(case when is_credit_note(n.document_number) then -n.gross else n.gross end)
        from active_notes(d.id) n
    ), 0.00)
    from documents d
    where d.company_id = current_company() and d.id = p_invoice
$$;

create or replace function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original',
        'printed the original receipt', 'confirmed a draft from a copy',
        'confirmed the totals of a duplicate', 'confirmed a series that the copy doesn''t know',
        'confirmed an invoice-receipt after the day of the payment',
        'confirmed that an invoice wasn''t the one that was paid', 'confirmed a repeated payment',
        'confirmed cash in a large sale'
    );
