-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Which key each version is. Despacho n.º 8632/2014, 2.1.3: each document keeps the version of the key that
-- signed it, and the versions are numbers in sequence. If a new key took the number of an old one, nobody
-- could tell the documents of the old one from documents that were changed.

-- Of the installation, and not of a company: every company signs with the same keys. It has nothing to
-- hide, but the application doesn't need to read it.
create table signing_keys (
    version integer primary key check (version > 0),
    -- In DER. To compare, and to get it back if the folder of the keys is lost. It never proves by itself that a
    -- document is right: whoever changed the documents here could also have changed this.
    -- Null if it signed documents before this table, and no document has proved yet which key it is.
    public_key bytea check (length(public_key) between 1 and 1000),
    noted_at timestamptz not null default clock_timestamp()
);

-- It has no company to separate, but whoever isn't here sees nothing, even with the right to read it.
alter table signing_keys enable row level security;
alter table signing_keys force row level security;
create policy of_the_installation on signing_keys to open_fatura_owner, open_fatura_checks using (true);

-- Whatever the account. Only a version that nobody knew yet can get its key.
create function keep_key() returns trigger language plpgsql as $$
begin
    if new.version <> old.version or old.public_key is not null or new.public_key is null then
        raise exception 'a version is always of the same key' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger always_the_same_key before update on signing_keys
    for each row execute function keep_key();
create trigger never_goes_away before delete on signing_keys
    for each row execute function refuse_change();
create trigger never_emptied before truncate on signing_keys
    for each statement execute function refuse_change();

-- The versions of the documents that already exist. The keys aren't in the database, so this can't say which
-- they are. The owner of the tables only sees one company at a time.
do $$
declare
    ids uuid[];
    company uuid;
begin
    execute 'set local role open_fatura_access';
    select array_agg(id) into ids from companies;
    execute 'reset role';
    foreach company in array coalesce(ids, '{}') loop
        perform set_config('open_fatura.company_id', company::text, true);
        insert into signing_keys (version)
            select distinct key_version from documents where company_id = current_company()
            on conflict do nothing;
    end loop;
    perform set_config('open_fatura.company_id', '', true);
end $$;

-- Whether this is the key of the version, which becomes it if the version is new. The first document of a
-- key waits for another first one, only until that one is saved.
create function claim_key(p_version integer, p_public_key bytea) returns void
    language plpgsql as $$
declare
    known bytea;
begin
    if p_public_key is null then
        raise exception 'a document needs its key' using errcode = 'restrict_violation';
    end if;
    insert into signing_keys (version, public_key) values (p_version, p_public_key)
        on conflict do nothing;
    if found then
        return;
    end if;
    select public_key into known from signing_keys where version = p_version;
    if known is null then
        raise exception 'no document proved which key this version is'
            using errcode = 'restrict_violation', constraint = 'key_is_proved';
    end if;
    if known <> p_public_key then
        raise exception 'this version is of another key'
            using errcode = 'restrict_violation', constraint = 'key_is_the_same';
    end if;
end $$;
revoke execute on function claim_key from public;

-- For the check that runs when the program starts and every day, which is who reads the documents. It can
-- only say which key an old version is, once.
create function prove_key(p_version integer, p_public_key bytea) returns void
    language sql security definer set search_path = public, pg_temp as $$
    update signing_keys set public_key = p_public_key, noted_at = clock_timestamp()
        where version = p_version and public_key is null
$$;
revoke execute on function prove_key from public;
grant execute on function prove_key to open_fatura_checks;
grant select on signing_keys to open_fatura_checks;

-- The same as before, but it also says which key signed the document.
drop function issue_document;
create function issue_document(p_document jsonb, p_public_key bytea) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company uuid := current_company();
    document documents := jsonb_populate_record(
        null::documents,
        p_document || jsonb_build_object(
            'company_id', company,
            'saved_at', to_timestamp((p_document ->> 'saved_at')::bigint),
            'content_hash', '\x' || (p_document ->> 'content_hash')
        )
    );
begin
    perform session_code();
    -- The time belongs to this transaction, like the number and the signature.
    if document.saved_at not between date_trunc('second', transaction_timestamp())
        and clock_timestamp()
    then
        raise exception 'the time isn''t the one of this transaction'
            using errcode = 'restrict_violation';
    end if;

    if not exists (
        select from series
        where company_id = current_company() and id = document.series_id
            and cash_vat = document.cash_vat
    ) then
        raise exception 'the series has another VAT scheme' using errcode = 'restrict_violation';
    end if;
    -- The triggers check the number and move the series. They also lock the identity of the
    -- customer and the products, so from here on nobody can change it.
    insert into documents select document.*;
    insert into document_lines
        select line.*
        from jsonb_array_elements(p_document -> 'lines') as item,
            jsonb_populate_record(
                null::document_lines,
                item || jsonb_build_object('company_id', company, 'document_id', document.id)
            ) as line;
    if not found then
        raise exception 'a document needs lines' using errcode = 'restrict_violation';
    end if;

    -- The copies were made before that, so something can have changed in between.
    if document.customer_id is not null
        and split_part(document.document_number, ' ', 1) not in ('NC', 'ND')
        and not exists (
            select from customers
            where company_id = current_company() and id = document.customer_id
                and code = document.customer_code
                and coalesce(nif, '999999990') = document.customer_nif
                and name = document.customer_name
        )
    then
        raise exception 'the customer changed' using errcode = 'serialization_failure';
    end if;
    if exists (
        select from document_lines l
        where l.company_id = current_company() and l.document_id = document.id and not exists (
            select from products p
            where p.company_id = current_company() and p.id = l.product_id
                and p.code = l.product_code and p.description = l.product_description
        )
    ) then
        raise exception 'a product changed' using errcode = 'serialization_failure';
    end if;

    delete from drafts where company_id = current_company() and id = document.id;
    if not found then
        raise exception 'the document needs a draft' using errcode = 'restrict_violation';
    end if;
    -- Nothing here waits for anyone else after this one, so two documents never wait for each other.
    perform claim_key(document.key_version, p_public_key);
end $$;
revoke execute on function issue_document from public;
grant execute on function issue_document to open_fatura_app;
