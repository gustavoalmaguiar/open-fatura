-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Whoever isn't a taxable person can ask for their NIF in an invoice and say nothing else (Código do IVA, article
-- 36(16)). Their name isn't mandatory there (article 36(5)(a)), but SAF-T has to have one, so it's `Omisso`, as the AT
-- says for a record with only a NIF (frequently asked question 2755).

-- What the company knows. Documents and SAF-T have the word, and nobody has to see it anywhere else.
create function known_name(p_name text) returns text language sql immutable parallel safe
    return nullif(p_name, 'Omisso');

-- A taxable person needs the name, and without a NIF there would be nobody. `not valid` leaves the records of before as
-- they are, and nothing new gets in without it.
alter table customers add constraint customers_have_name check (
    known_name(name) is not null
    or (nif is not null and nif <> '999999990' and is_taxable_person is not null and not is_taxable_person)
) not valid;

-- Nobody looks for the word, and it isn't a name to put in order either. Whoever has no name comes after everybody else,
-- by their NIF. The letter is the last one there is.
alter table customers
    alter column sorted_by set expression as (
        coalesce(simple_text(known_name(name)), U&'\+10FFFD' || nif, U&'\+10FFFD')
    ),
    alter column looked_in set expression as (
        simple_text(coalesce(known_name(name), '') || chr(10) || code || chr(10) || coalesce(nif, ''))
    ),
    alter column words set expression as (simple_words(coalesce(known_name(name), ''))),
    alter column letters set expression as (without_numbers(coalesce(known_name(name), '') || chr(10) || code)),
    alter column numbers set expression as (only_numbers(coalesce(known_name(name), '')));
