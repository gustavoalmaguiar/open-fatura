-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Where the customers of a company answer, when they get something by email. Only an administrator changes it: with
-- another one, the answers would go to someone else.

alter table companies add column email text check (
    -- As in `customer_emails` (0039_customer_emails.sql). The application says what is wrong with an address.
    length(email) <= 254
    and email !~ '^-'
    and email ~ '^[A-Za-z0-9.!#$%&''*+/=?^_`{|}~-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$'
);
grant update (email) on companies to open_fatura_access;

-- Who changed it, for everyone in the company to see beside it. In the log alone, nobody would notice.
create index audit_log_company_email on audit_log (company_id, at)
    where action in ('changed the email of the company', 'confirmed the email of the company');

-- A copy of the database that was put back brings the address that it had, and someone may have changed it since then.
-- Until an administrator says that it's still right, the answers could go to someone else.
create function company_email_is_from_a_copy() returns boolean language sql stable as $$
    select coalesce(
        (select c.email is not null from companies c where c.id = current_company())
        and (select max(r.at) from restorations r where r.company_id = current_company()) > (
            select max(a.at) from audit_log a
            where a.company_id = current_company()
                and a.action in ('changed the email of the company', 'confirmed the email of the company')
        ), false)
$$;
revoke execute on function company_email_is_from_a_copy from public;
grant execute on function company_email_is_from_a_copy to open_fatura_app, open_fatura_access;
grant select (at) on restorations to open_fatura_access;
grant select (company_id, action, at) on audit_log to open_fatura_access;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- By itself, and not in `change_company`: a screen that doesn't show it can't erase it. The revision is the one of the
-- company. Gives the new one, or the one that it has if there is nothing to change. Saving the same after a copy was put
-- back says that it's still right.
create function change_company_email(p_revision bigint, p_email text) returns bigint
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    company companies;
begin
    perform current_admin();
    select * into company from companies where id = current_company();
    if company.email is not distinct from p_email then
        if company_email_is_from_a_copy() then
            perform log_admin('confirmed the email of the company', '{}');
        end if;
        return company.revision;
    end if;
    perform refuse_old_revision(p_revision, company.revision);
    update companies c set email = p_email where c.id = current_company()
        returning c.revision into company.revision;
    -- Without the address. It can be the one of a person, and nothing leaves the log.
    perform log_admin('changed the email of the company', '{}');
    return company.revision;
end $$;

revoke execute on function change_company_email from public;
grant execute on function change_company_email to open_fatura_app;

reset role;
revoke create on schema public from open_fatura_access;
