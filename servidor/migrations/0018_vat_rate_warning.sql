-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Someone confirms a VAT rate that isn't the one of the law, and the log says who.

-- What the application can write in the log by itself. Only functions write the rest, such as who gave access to
-- whom. Whoever adds one replaces this function, and the rule below stays.
create function application_logs(action text) returns boolean language sql immutable
    return action in (
        'confirmed a date in the future', 'confirmed a clock that is behind',
        'confirmed that the price had no VAT', 'confirmed an unusual VAT rate',
        'confirmed a repeated receipt', 'exported SAF-T', 'printed the original'
    );

drop policy only_functions_log_the_rest on audit_log;
do $$
begin
    execute format(
        'create policy only_functions_log_the_rest on audit_log as restrictive for insert
         with check (current_user in (%L, ''open_fatura_access'') or application_logs(action))',
        current_user
    );
end $$;
