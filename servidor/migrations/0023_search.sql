-- SPDX-License-Identifier: AGPL-3.0-or-later
-- What someone looks for in the records, already without accents and in small letters. Working it out took most of
-- the time of a search, and now it's only done when a record changes.

-- `joao` finds `João`, and `Álvaro` isn't after `Zulmira`. It's always the same, whatever the language of the
-- database.
create function simple_text(p_text text) returns text language sql immutable parallel safe
    return lower(regexp_replace(normalize(p_text, NFD), '[\u0300-\u036f]', '', 'g')
        collate pg_c_utf8);

-- For a search with mistakes, what has digits and what doesn't are never looked for in the same way. A word can have a
-- mistake. A number, a code or `M6` can't, because another one is another person or another product.
--
-- The same functions read a record and what someone wrote, so both are always cut in the same places: only spaces
-- separate what has digits. They have the names of the schemas because a restored backup looks in none. They also say
-- how letters are read, because in the language C only the ones from A to Z would be letters.

-- The same digit has many shapes, and `５` is a 5. But `10²` isn't 102, `1½` isn't 11/2 and `Ⅷ` isn't a word. So
-- every other number of Unicode, and every sign that has one, gets a mark on both sides, which nobody has on a
-- keyboard. It only looks like itself, and it's never left out as if nobody had written it.
--
-- These are the ones that Unicode 18 calls numbers (Nd, Nl and No), and the ones with digits in their NFKC. The digits
-- that NFKC makes plain aren't here, nor are the units, such as the square metre in one sign. The last one is the 10 of
-- a telephone, which is only a picture for Unicode.
--
-- And every dash is the one of a keyboard.
create function one_writing(p_text text) returns text language sql immutable parallel safe
    return regexp_replace(public.simple_text(normalize(
        regexp_replace(p_text, '([' ||
            '\u00B2\u00B3\u00B9\u00BC-\u00BE\u0660-\u0669\u06F0-\u06F9\u07C0-\u07C9\u0966-\u096F\u09E6-\u09EF' ||
            '\u09F4-\u09F9\u0A66-\u0A6F\u0AE6-\u0AEF\u0B66-\u0B6F\u0B72-\u0B77\u0BE6-\u0BF2\u0C66-\u0C6F' ||
            '\u0C78-\u0C7E\u0CE6-\u0CEF\u0D58-\u0D5E\u0D66-\u0D78\u0DE6-\u0DEF\u0E50-\u0E59\u0ED0-\u0ED9' ||
            '\u0F20-\u0F33\u1040-\u1049\u1090-\u1099\u1369-\u137C\u16EE-\u16F0\u17E0-\u17E9\u17F0-\u17F9' ||
            '\u1810-\u1819\u1946-\u194F\u19D0-\u19DA\u1A80-\u1A89\u1A90-\u1A99\u1B50-\u1B59\u1BB0-\u1BB9' ||
            '\u1C40-\u1C49\u1C50-\u1C59\u2070\u2074-\u2079\u2080-\u2089\u2150-\u2182\u2185-\u2189\u2460-\u249B' ||
            '\u24EA-\u24FF\u2776-\u2793\u2CFD\u3007\u3021-\u3029\u3038-\u303A\u3192-\u3195\u3220-\u3229' ||
            '\u3248-\u324F\u3251-\u325F\u3280-\u3289\u32B1-\u32CB\u3358-\u3370\u3378\u3379\u33E0-\u33FE' ||
            '\uA620-\uA629\uA6E6-\uA6EF\uA830-\uA835\uA8D0-\uA8D9\uA900-\uA909\uA9D0-\uA9D9\uA9F0-\uA9F9' ||
            '\uAA50-\uAA59\uABF0-\uABF9\U00010107-\U00010133\U00010140-\U00010178\U0001018A\U0001018B' ||
            '\U000102E1-\U000102FB\U00010320-\U00010323\U00010341\U0001034A\U000103D1-\U000103D5' ||
            '\U000104A0-\U000104A9\U00010858-\U0001085F\U00010879-\U0001087F\U000108A7-\U000108AF' ||
            '\U000108FB-\U000108FF\U00010916-\U0001091B\U000109BC\U000109BD\U000109C0-\U000109CF' ||
            '\U000109D2-\U000109FF\U00010A40-\U00010A48\U00010A7D\U00010A7E\U00010A9D-\U00010A9F' ||
            '\U00010AEB-\U00010AEF\U00010B58-\U00010B5F\U00010B78-\U00010B7F\U00010BA9-\U00010BAF' ||
            '\U00010CFA-\U00010CFF\U00010D30-\U00010D39\U00010D40-\U00010D49\U00010E60-\U00010E7E' ||
            '\U00010F1D-\U00010F26\U00010F51-\U00010F54\U00010FC5-\U00010FCB\U00011052-\U0001106F' ||
            '\U000110F0-\U000110F9\U00011136-\U0001113F\U000111D0-\U000111D9\U000111E1-\U000111F4' ||
            '\U000112F0-\U000112F9\U00011450-\U00011459\U000114D0-\U000114D9\U00011650-\U00011659' ||
            '\U000116C0-\U000116C9\U000116D0-\U000116E3\U00011730-\U0001173B\U000118E0-\U000118F2' ||
            '\U00011950-\U00011959\U00011BF0-\U00011BF9\U00011C50-\U00011C6C\U00011D50-\U00011D59' ||
            '\U00011DA0-\U00011DA9\U00011DE0-\U00011DE9\U00011F50-\U00011F59\U00011FC0-\U00011FD4' ||
            '\U00012400-\U0001246F\U00012475-\U0001247F\U00012550-\U00012686\U00016130-\U00016139' ||
            '\U00016A60-\U00016A69\U00016AC0-\U00016AC9\U00016B50-\U00016B59\U00016B5B-\U00016B61' ||
            '\U00016D70-\U00016D79\U00016E80-\U00016E96\U00016FF4-\U00016FF6\U0001CCF0-\U0001CCF9' ||
            '\U0001D2C0-\U0001D2D3\U0001D2E0-\U0001D2F3\U0001D360-\U0001D378\U0001E140-\U0001E149' ||
            '\U0001E2F0-\U0001E2F9\U0001E4F0-\U0001E4F9\U0001E5F1-\U0001E5FA\U0001E8C7-\U0001E8CF' ||
            '\U0001E950-\U0001E959\U0001EC71-\U0001ECAB\U0001ECAD-\U0001ECAF\U0001ECB1-\U0001ECB4' ||
            '\U0001ED01-\U0001ED2D\U0001ED2F-\U0001ED3D\U0001F100-\U0001F10C\U0001F51F'
            || '])', U&'\E000\\1\E000', 'g'),
        NFKC
    )), '[\u058A\u05BE\u1400\u1806\u2010-\u2015\u2043\u2212\u2E17\u2E1A\u2E3A\u2E3B\u2E40\u2E5D\u301C\u3030\u30A0\U00010EAD]', '-', 'g');

-- Without the `PT` of a NIF and the `+351` of a telephone, which not everybody writes. What is left is a number apart
-- from the one before.
create function without_country(p_text text) returns text language sql immutable parallel safe
    return regexp_replace(
        public.one_writing(p_text) collate pg_c_utf8,
        '(\mpt|\(?(\+|\m00)351\)?)[ .-]*(?=([0-9][ .-]{0,3}){9}($|[^0-9]))', ' , ', 'g'
    );

-- Everything that has no numbers. A letter that is too new for this Postgres is still something that someone wrote.
create function without_numbers(p_text text) returns text language sql immutable parallel safe
    return (
        select coalesce(string_agg(part, ' ' order by place), '')
        from regexp_split_to_table(without_country(p_text) collate pg_c_utf8, '\s+')
            with ordinality as parts(part, place)
        where part !~ '[0-9\uE000]'
            and (part ~ '[[:alpha:]]' or not unicode_assigned(part))
    );

-- The numbers in some pieces that come one after the other. Pieces that make exactly nine digits are one, as in a NIF or
-- in a telephone. The others stay as they are, because 1.5 isn't 15, and each one still counts. Neither a date nor a
-- size is a piece.
--
-- A dash with spaces around it is `-` here, and it's between two things: `912345678 - 913456789`. It's only inside a
-- number if it's between all of its pieces, or if there is nothing else.
create function read_pieces(p_pieces text[]) returns text[]
    language plpgsql immutable parallel safe as $$
declare
    first integer := 1;
    last integer;
    nine text;
    dashes boolean;
    spaces boolean;
    found text[] := '{}';
begin
    while first <= cardinality(p_pieces) loop
        nine := '';
        dashes := false;
        spaces := false;
        last := first;
        while length(nine) < 9 and p_pieces[last] ~ '^(-|[0-9]+|[0-9]{2,3}([.-][0-9]{3})+)$' loop
            dashes := dashes or p_pieces[last] = '-';
            spaces := spaces or (last > first and '-' <> all(p_pieces[last - 1:last]));
            nine := nine || regexp_replace(p_pieces[last], '[^0-9]', '', 'g');
            last := last + 1;
        end loop;
        if p_pieces[first] = '-' then
            first := first + 1;
        elsif length(nine) = 9 and (
            not dashes or not spaces
            or array_remove(p_pieces[:first - 1] || p_pieces[last:], '-') = '{}'
        ) then
            found := found || nine;
            first := last;
        else
            nine := regexp_replace(p_pieces[first], '[^0-9]', '', 'g');
            found := found || case when length(nine) >= 9 then nine else p_pieces[first] end;
            first := first + 1;
        end if;
    end loop;
    return found;
end $$;

-- Everything that has digits, whole. A comma ends a number, and one that is already whole, or a date, has no more
-- pieces.
create function only_numbers(p_text text) returns text[] language plpgsql immutable parallel safe as $$
declare
    part text;
    ends boolean;
    pieces text[] := '{}';
    found text[] := '{}';
begin
    foreach part in array
        regexp_split_to_array(public.without_country(p_text) collate pg_c_utf8, '\s+') || ''::text
    loop
        ends := part ~ '[,;]$';
        part := btrim(part, ',;:."''()');
        if part ~ '^-+$' then
            part := '-';
        end if;
        if part = '-' or (part ~ '^[+]?[0-9][0-9.()-]*$' and part !~ '[0-9]{9}') then
            pieces := pieces || part;
            continue when not ends;
            part := '';
        end if;
        found := found || public.read_pieces(pieces);
        pieces := '{}';
        if part ~ '^[+]?[0-9][0-9./()-]*$' then
            found := found || case
                when part ~ '[0-9]{9}' then array_remove(regexp_split_to_array(part, '[^0-9]+'), '')
                else public.read_pieces(array[part])
            end;
        elsif part ~ '[0-9\uE000]' then
            found := found || part;
        end if;
    end loop;
    return found;
end $$;

-- What separates two words isn't part of any.
create function simple_words(p_text text) returns text[] language sql immutable parallel safe
    return array_remove(string_to_array(
        translate(without_numbers(p_text), E'\n\r\t,.;:-/&()"\'', '              '), ' '
    ), '');

-- Nobody writes these. In `looked_in`, each field is in a line of its own. The order is the one of the letters, and
-- not the one of the language of the database.
--
-- The others are for a search with mistakes: `words` can have one, `letters` is where a right word can also be, and
-- what is in `numbers` has to be the same. What is in `codes` can also be only begun.
alter table customers
    add column sorted_by text collate pg_c_utf8
        generated always as (simple_text(name)) stored,
    add column looked_in text collate pg_c_utf8 generated always as (
        simple_text(name || chr(10) || code || chr(10) || coalesce(nif, ''))
    ) stored,
    add column words text[] generated always as (simple_words(name)) stored,
    add column letters text generated always as (
        without_numbers(name || chr(10) || code)
    ) stored,
    add column numbers text[] generated always as (only_numbers(name)) stored,
    add column codes text[] generated always as (
        only_numbers(code) || only_numbers(coalesce(nif, ''))
    ) stored;
alter table products
    add column sorted_by text collate pg_c_utf8
        generated always as (simple_text(description)) stored,
    add column looked_in text collate pg_c_utf8 generated always as (
        simple_text(description || chr(10) || code)
    ) stored,
    add column words text[] generated always as (simple_words(description)) stored,
    add column letters text generated always as (
        without_numbers(description || chr(10) || code)
    ) stored,
    add column numbers text[] generated always as (only_numbers(description)) stored,
    add column codes text[] generated always as (only_numbers(code)) stored;

-- The same as before, without the columns that Postgres works out. It only does it after this, so here they are
-- always empty, and a document that locks a record would look like someone had changed it.
create or replace function count_record_change() returns trigger language plpgsql as $$
declare
    others text[] := array[
        'has_documents', 'revision',
        'sorted_by', 'looked_in', 'words', 'letters', 'numbers', 'codes'
    ];
begin
    new.revision := old.revision
        + case when to_jsonb(new) - others = to_jsonb(old) - others then 0 else 1 end;
    return new;
end $$;
