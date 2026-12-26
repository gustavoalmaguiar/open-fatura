-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The law is Despacho n.º 8632/2014, unless it says otherwise.

-- Neither the separation between companies nor its functions work with these privileges.
do $$
begin
    if exists (
        select from pg_roles
        where rolname in (current_user, 'open_fatura_app') and (rolsuper or rolbypassrls)
    ) then
        raise exception 'the accounts can''t be superusers or have BYPASSRLS';
    end if;
end $$;

-- The company of the current transaction. Without one, no row can be seen or written.
create function current_company() returns uuid language sql stable
    return nullif(current_setting('open_fatura.company_id', true), '')::uuid;

create table companies (
    id uuid primary key default uuidv7(),
    nif text not null check (nif ~ '^[1-9][0-9]{8}$'),
    name text not null,
    address text not null,
    city text not null,
    postal_code text not null,
    -- Documents carry the local time of whoever issues them (docs/duvidas-at.md, 4.2).
    time_zone text not null default 'Europe/Lisbon'
        check (time_zone in ('Europe/Lisbon', 'Atlantic/Madeira', 'Atlantic/Azores')),
    -- Cash accounting scheme for VAT.
    cash_vat boolean not null default false
);

-- Whoever can sign in. What a company knows about a person is in `memberships`, because another
-- company can't see it or change it.
create table users (
    id uuid primary key default uuidv7()
);

-- Whoever leaves gets a date in `removed_at`. The row stays, because the code of a user is never
-- used again (3.3.6).
create table memberships (
    company_id uuid not null references companies,
    user_id uuid not null references users,
    -- `SourceID` in SAF-T, which takes 30 characters.
    code text not null check (code ~ '^[A-Za-z0-9._@-]{1,30}$'),
    name text not null,
    role text not null check (role in ('admin', 'member')),
    removed_at timestamptz,
    primary key (company_id, user_id)
);
create unique index memberships_code on memberships (company_id, lower(code));

create table series (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    kind text not null check (kind in ('FT', 'FS', 'FR', 'ND', 'NC')),
    -- The same rule as `is_series_identifier` in the engine.
    code text not null check (
        length(code) <= 35
        and code ~ '^[A-Za-z0-9]+([._-][A-Za-z0-9]+)*$'
        and code !~* '^AT'
    ),
    -- Given by the AT. It goes in the ATCUD.
    validation_code text not null check (validation_code ~ '^[A-Za-z0-9]{8,}$'),
    -- No real document can be issued before the AT certifies the program. Until then, documents
    -- are for training, in series of their own (1.5). Removing this check needs a new migration.
    training boolean not null default true constraint series_only_for_training check (training),
    last_number bigint not null default 0,
    last_saved_at timestamptz,
    closed_at timestamptz,
    primary key (company_id, id),
    check ((last_number = 0) = (last_saved_at is null)),
    -- Otherwise two documents would have the same ATCUD.
    unique (company_id, validation_code)
);
-- An identifier is never used twice for the same type (1.8). The AT ignores upper and lower case.
create unique index series_code on series (company_id, kind, lower(code));

create table customers (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    -- `CustomerID` in SAF-T. The generic customer of final consumers has this name there.
    code text not null check (
        length(code) between 1 and 30 and lower(code) <> 'consumidor final'
    ),
    -- Without the country. Null if it isn't known. SAF-T takes 30 characters, and the QR code uses
    -- `*` to separate its fields.
    nif text check (length(nif) between 1 and 30 and nif !~ '[\s*]'),
    name text not null,
    address text not null,
    city text not null,
    postal_code text not null,
    country text not null,
    has_documents boolean not null default false,
    primary key (company_id, id),
    unique (company_id, code)
);

create table products (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    -- `ProductCode` in SAF-T.
    code text not null check (length(code) between 1 and 60),
    kind text not null check (kind in ('P', 'S', 'O', 'E', 'I')),
    description text not null,
    unit text not null,
    has_documents boolean not null default false,
    primary key (company_id, id),
    unique (company_id, code)
);

-- Drafts can have mistakes and be incomplete. Everything is checked when the document is issued.
create table drafts (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    -- Goes up with every change, lines included. Whoever issues says which version they saw, so
    -- that nobody issues something else that was saved in the meantime.
    version integer not null default 1,
    series_id uuid not null,
    -- Null for a final consumer.
    customer_id uuid,
    -- Null for the day in which it's issued.
    date date,
    primary key (company_id, id),
    foreign key (company_id, series_id) references series,
    foreign key (company_id, customer_id) references customers
);

create table draft_lines (
    company_id uuid not null,
    draft_id uuid not null,
    line_number smallint not null check (line_number > 0),
    product_id uuid,
    -- Null for the description of the product.
    description text,
    quantity numeric,
    unit_price numeric,
    discount_percent numeric not null default 0,
    tax_region text not null default 'PT',
    vat_category text,
    vat_percent numeric,
    exemption_code text,
    -- When the goods were sent or the service was provided. Null for the date of the document.
    tax_point_date date,
    primary key (company_id, draft_id, line_number),
    foreign key (company_id, draft_id) references drafts on delete cascade,
    foreign key (company_id, product_id) references products
);

-- Everything the document says is copied here, because a reprint has to be equal to the original
-- even if the customer moves (2.2.15). Amounts have no fixed scale, because `numeric(12, 2)` would
-- round them without a warning.
create table documents (
    company_id uuid not null,
    -- The one of its draft, so that a draft can't become two documents.
    id uuid not null,
    series_id uuid not null,
    number bigint not null check (number > 0),
    -- As it was signed, such as `FT A/1`.
    document_number text not null,
    atcud text not null,
    date date not null,
    -- Local time, as it was signed. `saved_at` is the one that tells the order.
    system_entry_date timestamp not null,
    saved_at timestamptz not null,
    user_code text not null,
    cash_vat boolean not null,
    -- What the header shows. In training series it's who makes the program, not the company (1.5).
    issuer_nif text not null,
    issuer_name text not null,
    issuer_address text not null,
    issuer_city text not null,
    issuer_postal_code text not null,
    -- Null for a final consumer.
    customer_id uuid,
    customer_code text not null,
    customer_nif text not null,
    customer_name text not null,
    customer_address text not null,
    customer_city text not null,
    customer_postal_code text not null,
    customer_country text not null,
    -- What is charged at each VAT rate, with the amounts as text. They aren't worked out again,
    -- because the rounding may still change (docs/duvidas-at.md, 3.1 to 3.3).
    taxes jsonb not null check (jsonb_typeof(taxes) = 'array'),
    -- Below infinity also leaves out NaN.
    net numeric not null check (net >= 0 and net < 'infinity' and scale(net) = 2),
    vat numeric not null check (vat >= 0 and vat < 'infinity' and scale(vat) = 2),
    gross numeric not null,
    signature text not null check (length(signature) = 172),
    key_version integer not null check (key_version > 0),
    -- SHA-256 of all of the above and of the lines. The signature only covers the date, the time,
    -- the number and the total.
    content_hash bytea not null check (length(content_hash) = 32),
    constraint documents_total check (gross = net + vat and scale(gross) = 2),
    primary key (company_id, id),
    unique (company_id, series_id, number),
    foreign key (company_id, series_id) references series
);

create table document_lines (
    company_id uuid not null,
    document_id uuid not null,
    line_number smallint not null check (line_number > 0),
    product_id uuid not null,
    product_code text not null,
    product_kind text not null,
    product_description text not null,
    description text not null,
    unit text not null,
    quantity numeric not null check (quantity >= 0 and quantity < 'infinity'),
    unit_price numeric not null check (unit_price >= 0 and unit_price < 'infinity'),
    discount_percent numeric not null check (discount_percent between 0 and 100),
    tax_region text not null,
    vat_category text not null,
    vat_percent numeric not null check (vat_percent between 0 and 100),
    exemption_code text check ((exemption_code is null) = (vat_percent > 0)),
    -- As it was printed (2.2.14).
    exemption_mention text check ((exemption_mention is null) = (exemption_code is null)),
    tax_point_date date not null,
    primary key (company_id, document_id, line_number),
    foreign key (company_id, document_id) references documents
);

-- A document with a row here is cancelled. The document itself stays as it was.
create table cancellations (
    company_id uuid not null,
    document_id uuid not null,
    user_code text not null,
    -- Local time and UTC, as in documents.
    system_entry_date timestamp not null,
    saved_at timestamptz not null,
    -- `Reason` in SAF-T.
    reason text not null check (length(reason) between 1 and 50),
    primary key (company_id, document_id),
    foreign key (company_id, document_id) references documents
);

create table audit_log (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    at timestamptz not null default clock_timestamp(),
    -- Null if it was the program.
    user_code text,
    action text not null,
    details jsonb not null default '{}',
    primary key (company_id, id)
);

-- While one of these is open, the company can't issue anything (Decreto-Lei n.º 28/2019, article
-- 11(2)(c)). Only the owner of the tables can close it, once there is a technical report.
create table integrity_failures (
    company_id uuid not null references companies,
    id uuid not null default uuidv7(),
    found_at timestamptz not null default clock_timestamp(),
    problem text not null,
    report text,
    closed_at timestamptz check (closed_at is null or report is not null),
    primary key (company_id, id)
);
create index integrity_failures_open on integrity_failures (company_id) where closed_at is null;

-- Separation between companies. `force` applies it to the owner of the tables too.
do $$
declare
    name text;
begin
    foreach name in array array[
        'memberships', 'series', 'customers', 'products', 'drafts', 'draft_lines', 'documents',
        'document_lines', 'cancellations', 'audit_log', 'integrity_failures'
    ] loop
        execute format('alter table %I enable row level security', name);
        execute format('alter table %I force row level security', name);
        execute format(
            'create policy same_company on %I using (company_id = current_company())', name
        );
    end loop;
end $$;

alter table companies enable row level security;
alter table companies force row level security;
create policy same_company on companies using (id = current_company());

-- A person can work in several companies.
alter table users enable row level security;
alter table users force row level security;
create policy same_company on users
    using (exists (select from memberships where user_id = users.id));
create policy anyone_new on users for insert with check (current_company() is not null);

-- Rows that never change and never go away, whatever the account.
create function refuse_change() returns trigger language plpgsql as $$
begin
    raise exception '% never change or go away', tg_table_name using errcode = 'restrict_violation';
end $$;

do $$
declare
    name text;
begin
    foreach name in array array['documents', 'document_lines', 'cancellations', 'audit_log'] loop
        execute format(
            'create trigger never_changes before update or delete on %I
             for each row execute function refuse_change()', name
        );
    end loop;
    -- These can change, but not go away.
    foreach name in array array[
        'companies', 'users', 'memberships', 'series', 'integrity_failures'
    ] loop
        execute format(
            'create trigger never_goes_away before delete on %I
             for each row execute function refuse_change()', name
        );
    end loop;
    foreach name in array array[
        'companies', 'users', 'memberships', 'series', 'integrity_failures', 'documents',
        'document_lines', 'cancellations', 'audit_log'
    ] loop
        execute format(
            'create trigger never_emptied before truncate on %I
             for each statement execute function refuse_change()', name
        );
    end loop;
end $$;

-- A new line would change a document that already exists, so lines only come together with it.
create function refuse_later_lines() returns trigger language plpgsql as $$
begin
    if exists (
        select from added
        where not exists (
            select from documents
            where documents.company_id = added.company_id
                and documents.id = added.document_id
                and documents.xmin = pg_current_xact_id()::xid
        )
    ) then
        raise exception 'issued documents don''t take new lines'
            using errcode = 'restrict_violation';
    end if;
    return null;
end $$;
create trigger only_with_the_document after insert on document_lines
    referencing new table as added
    for each statement execute function refuse_later_lines();

-- A document takes the next number of its series, and the series moves with it (1.6). It also marks
-- the customer, which can't change its identity from then on.
create function take_next_number() returns trigger language plpgsql as $$
declare
    of_series series;
begin
    if exists (
        select from integrity_failures
        where company_id = new.company_id and closed_at is null
    ) then
        raise exception 'the company is stopped' using errcode = 'restrict_violation';
    end if;
    update series set last_number = new.number, last_saved_at = new.saved_at
        where company_id = new.company_id and id = new.series_id
            and last_number = new.number - 1
        returning * into of_series;
    if not found then
        raise exception 'the number isn''t the next one in the series'
            using errcode = 'restrict_violation';
    end if;
    if new.document_number <> format('%s %s/%s', of_series.kind, of_series.code, new.number)
        or new.atcud <> format('%s-%s', of_series.validation_code, new.number)
    then
        raise exception 'the number isn''t from this series' using errcode = 'restrict_violation';
    end if;
    update customers set has_documents = true
        where company_id = new.company_id and id = new.customer_id and not has_documents;
    return new;
end $$;
create trigger takes_next_number before insert on documents
    for each row execute function take_next_number();

create function mark_products() returns trigger language plpgsql as $$
begin
    -- In order, so that two documents never wait for each other.
    perform from products
        where not has_documents
            and (company_id, id) in (select company_id, product_id from added)
        order by id for update;
    if found then
        update products set has_documents = true
            where not has_documents
                and (company_id, id) in (select company_id, product_id from added);
    end if;
    return null;
end $$;
create trigger marks_products after insert on document_lines
    referencing new table as added
    for each statement execute function mark_products();

-- Of a series, only the last number and the closing date change.
create function check_series_change() returns trigger language plpgsql as $$
begin
    if (new.company_id, new.id, new.kind, new.code, new.validation_code, new.training)
        is distinct from
        (old.company_id, old.id, old.kind, old.code, old.validation_code, old.training)
    then
        raise exception 'the identity of a series never changes'
            using errcode = 'restrict_violation';
    end if;
    -- 1.6: numbers are continuous.
    if new.last_number not in (old.last_number, old.last_number + 1) then
        raise exception 'the numbers of a series have no gaps' using errcode = 'restrict_violation';
    end if;
    -- 1.9: a series that was closed isn't used again.
    if old.closed_at is not null then
        raise exception 'the series is closed' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger only_moves_forward before update on series
    for each row execute function check_series_change();

create function count_draft_change() returns trigger language plpgsql as $$
begin
    new.version := old.version + 1;
    return new;
end $$;
create trigger counts_changes before update on drafts
    for each row execute function count_draft_change();

-- This also makes whoever changes a line wait while the draft is being issued.
create function count_draft_line_change() returns trigger language plpgsql as $$
begin
    update drafts set date = date
        where (company_id, id) in (select company_id, draft_id from changed);
    return null;
end $$;
create trigger counts_new_lines after insert on draft_lines
    referencing new table as changed
    for each statement execute function count_draft_line_change();
create trigger counts_changed_lines after update on draft_lines
    referencing new table as changed
    for each statement execute function count_draft_line_change();
create trigger counts_deleted_lines after delete on draft_lines
    referencing old table as changed
    for each statement execute function count_draft_line_change();

create function check_membership_change() returns trigger language plpgsql as $$
begin
    if (new.company_id, new.user_id, new.code) <> (old.company_id, old.user_id, old.code) then
        raise exception 'the code of a user never changes' using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger keeps_its_code before update on memberships
    for each row execute function check_membership_change();

-- Customers and products with issued documents.
create function check_customer_change() returns trigger language plpgsql as $$
declare
    had_nif boolean := coalesce(old.nif, '999999990') <> '999999990';
    has_nif boolean;
begin
    if not old.has_documents then
        return case tg_op when 'DELETE' then old else new end;
    end if;
    if tg_op = 'DELETE' then
        raise exception 'the customer has documents' using errcode = 'restrict_violation';
    end if;
    has_nif := coalesce(new.nif, '999999990') <> '999999990';
    if (new.company_id, new.id, new.code, new.has_documents)
        <> (old.company_id, old.id, old.code, old.has_documents)
    then
        raise exception 'the customer has documents' using errcode = 'restrict_violation';
    end if;
    -- 3.3.3: the NIF can only be added.
    if had_nif and new.nif is distinct from old.nif then
        raise exception 'the NIF of a customer with documents never changes'
            using errcode = 'restrict_violation';
    end if;
    -- 3.3.4: without a NIF, the name can't change either.
    if not had_nif and not has_nif and new.name <> old.name then
        raise exception 'the name of a customer with documents and no NIF never changes'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger keeps_its_identity before update or delete on customers
    for each row execute function check_customer_change();

create function check_product_change() returns trigger language plpgsql as $$
begin
    if not old.has_documents then
        return case tg_op when 'DELETE' then old else new end;
    end if;
    if tg_op = 'DELETE' then
        raise exception 'the product has documents' using errcode = 'restrict_violation';
    end if;
    -- 3.3.5: the description can't change.
    if (new.company_id, new.id, new.code, new.description, new.has_documents)
        <> (old.company_id, old.id, old.code, old.description, old.has_documents)
    then
        raise exception 'the description of a product with documents never changes'
            using errcode = 'restrict_violation';
    end if;
    return new;
end $$;
create trigger keeps_its_identity before update or delete on products
    for each row execute function check_product_change();

-- What the application can do. It can't create documents yet.
grant select on all tables in schema public to open_fatura_app;
revoke select on _sqlx_migrations from open_fatura_app;
grant insert, update (name, address, city, postal_code, time_zone, cash_vat)
    on companies to open_fatura_app;
grant insert on users to open_fatura_app;
grant insert, update (name, role, removed_at) on memberships to open_fatura_app;
grant insert (company_id, id, kind, code, validation_code, training), update (closed_at)
    on series to open_fatura_app;
grant insert (company_id, id, code, nif, name, address, city, postal_code, country),
    update (code, nif, name, address, city, postal_code, country), delete
    on customers to open_fatura_app;
grant insert (company_id, id, code, kind, description, unit),
    update (code, kind, description, unit), delete
    on products to open_fatura_app;
grant insert (company_id, id, series_id, customer_id, date),
    update (series_id, customer_id, date), delete
    on drafts to open_fatura_app;
grant insert, update, delete on draft_lines to open_fatura_app;
grant insert (company_id, id, user_code, action, details) on audit_log to open_fatura_app;
grant insert (company_id, id, problem) on integrity_failures to open_fatura_app;
