-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The certificate of the program that created the series, or zero without one. The documents of a series say it for good,
-- also in a second copy, whatever the program has by then (Despacho n.º 8632/2014, 2.2.15 and 2.3.3).
--
-- No program has one yet. Removing this check needs a new migration, as with `series_only_for_training`.
alter table series add column certificate smallint not null default 0
    constraint series_without_certificate check (certificate = 0);

-- Apart from `check_series_change`, which has the rest of what never changes.
create function keep_certificate() returns trigger language plpgsql as $$
begin
    raise exception 'the certificate of a series never changes' using errcode = 'restrict_violation';
end $$;
create trigger certificate_never_changes before update on series
    for each row when (new.certificate is distinct from old.certificate) execute function keep_certificate();
