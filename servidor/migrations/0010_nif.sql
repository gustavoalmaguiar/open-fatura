-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A NIF copied from a page can bring a letter that nobody sees. A document can't have it, and the NIF of a
-- customer with documents never changes (Despacho n.º 8632/2014, 3.3.3), so the customer could never be
-- invoiced again. The ones that are already here stay.

-- The letters that a PDF leaves out, and every space. The application has the same list, in
-- `servidor/src/letters.rs`.
create function has_unseen_letter(p_text text) returns boolean language sql immutable
    return p_text ~ ('[\u0001-\u0020\u0085\u00a0\u00ad\u034f\u061c\u1680\u180b-\u180e\u2000-\u200f'
        || '\u2028-\u202f\u205f-\u206f\u3000\ufe00-\ufe0f\ufeff\U000e0000-\U000e0fff]');

create function check_customer_nif() returns trigger language plpgsql as $$
begin
    if has_unseen_letter(new.nif) then
        raise exception 'the NIF has a letter that nobody sees'
            using errcode = 'check_violation', constraint = 'customers_nif_letters';
    end if;
    return new;
end $$;
create trigger nif_is_visible before insert on customers
    for each row execute function check_customer_nif();
create trigger new_nif_is_visible before update of nif on customers
    for each row when (new.nif is distinct from old.nif) execute function check_customer_nif();
