-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A NIF copied from a page can bring a letter that nobody sees, or one that the PDF can't write. A document
-- can't have it, and the NIF of a customer with documents never changes (Despacho n.º 8632/2014, 3.3.3), so
-- the customer could never be invoiced again. The ones that are already here stay.

-- Only the letters, digits and signs that a NIF can have in Latin, Greek and Cyrillic. The PDF can write
-- more, such as a dash instead of a hyphen, but in a NIF that's a mistake too. Everything here can be
-- printed: a test compares it with the printing program.
create function nif_can_be_printed(p_nif text) returns boolean language sql immutable
    return p_nif !~ ('[^\u0021-\u007e\u00a1-\u00ac\u00ae-\u0148\u014a-\u01c3'
        || '\u0386\u0388-\u038a\u038c\u038e-\u03a1\u03a3-\u03ce\u0400-\u045f]');

create function check_customer_nif() returns trigger language plpgsql as $$
begin
    if not nif_can_be_printed(new.nif) then
        raise exception 'the NIF has a letter that is never in a NIF'
            using errcode = 'check_violation', constraint = 'customers_nif_letters';
    end if;
    return new;
end $$;
create trigger nif_can_be_seen before insert on customers
    for each row execute function check_customer_nif();
create trigger new_nif_can_be_seen before update of nif on customers
    for each row when (new.nif is distinct from old.nif) execute function check_customer_nif();
