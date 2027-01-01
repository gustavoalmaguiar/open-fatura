-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Takes the mark of a mistake away from an email.

-- One more each time that it's marked, or that the mark is taken away. It's the revision of both.
alter table sent_emails add column marks integer not null default 0;
alter table sent_emails no force row level security;
alter table sent_emails disable trigger only_takes_the_next_step;
update sent_emails set marks = 1 where mistake_at is not null;
alter table sent_emails enable trigger only_takes_the_next_step;
alter table sent_emails force row level security;
-- Odd while it's marked.
alter table sent_emails add constraint one_mark_after_the_other check ((mistake_at is not null) = (marks % 2 = 1));
grant update (marks) on sent_emails to open_fatura_access;

-- For each email, everyone in the company sees what was said about it. Only by company, because the rules that keep them
-- apart don't let Postgres look inside `details` before them, and there are few of these.
create index audit_log_email_mistakes on audit_log (company_id)
    where action in ('marked an email as a mistake', 'said that an email was right');

-- As in `0047_sent_emails.sql`, with one more step: the mark can go away. Only the functions of an administrator reach
-- these columns, and they write in the log who said it.
create or replace function only_the_next_step() returns trigger
    language plpgsql set search_path = public, pg_temp as $$
declare
    answer constant text[] := array['outcome', 'because', 'detail'];
    mistake constant text[] := array['mistake_by', 'mistake_at', 'marks'];
    address constant text[] := array['email', 'erased_by', 'erased_at'];
begin
    if new.outcome is not null and to_jsonb(new) - answer = to_jsonb(old) - answer
        -- Someone may have read that nobody knows, and sent a second copy. It stays like that.
        and waits_for_an_answer(old.outcome, old.at)
    then
        return new;
    end if;
    if old.mistake_at is null and new.mistake_at is not null
        and new.marks = old.marks + 1 and to_jsonb(new) - mistake = to_jsonb(old) - mistake
    then
        return new;
    end if;
    if old.mistake_at is not null and new.mistake_at is null and old.email is not null
        and new.marks = old.marks + 1 and to_jsonb(new) - mistake = to_jsonb(old) - mistake
    then
        return new;
    end if;
    if old.email is not null and new.email is null and (old.mistake_at is not null or is_address_due(old))
        and to_jsonb(new) - address = to_jsonb(old) - address
    then
        return new;
    end if;
    raise exception 'what was sent doesn''t change' using errcode = 'restrict_violation';
end $$;

grant create on schema public to open_fatura_access;
set local role open_fatura_access;

-- As in `0047_sent_emails.sql`, and nobody says anything about it in the meantime.
create or replace function erase_sent_address(p_id uuid, p_before_the_day boolean) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    sent sent_emails;
begin
    perform current_admin();
    select * into sent from sent_emails where company_id = current_company() and id = p_id for update;
    if not found or sent.email is null then
        return;
    end if;
    if not is_address_due(sent) then
        if sent.mistake_at is null then
            raise exception 'nobody said that it was a mistake'
                using errcode = 'check_violation', constraint = 'not_a_mistake';
        end if;
        if not coalesce(p_before_the_day, false) then
            raise exception 'it''s too soon to erase it'
                using errcode = 'check_violation', constraint = 'too_soon_to_erase';
        end if;
    end if;
    update sent_emails
        set email = null, erased_by = (current_session()).code, erased_at = clock_timestamp()
        where company_id = current_company() and id = p_id;
    perform log_admin('erased the address of an email', jsonb_build_object('email_id', p_id));
end $$;

-- Asking for what is already there changes nothing, with any revision.
drop function mark_email_mistake(uuid);
create function mark_email_mistake(p_id uuid, p_marks bigint) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    sent sent_emails;
begin
    perform current_admin();
    select * into sent from sent_emails where company_id = current_company() and id = p_id for update;
    if not found or sent.mistake_at is not null then
        return;
    end if;
    perform refuse_old_revision(p_marks, sent.marks);
    update sent_emails
        set mistake_by = (current_session()).code, mistake_at = clock_timestamp(), marks = marks + 1
        where company_id = current_company() and id = p_id;
    perform log_admin('marked an email as a mistake', jsonb_build_object('email_id', p_id));
end $$;
create function take_back_email_mistake(p_id uuid, p_marks bigint) returns void
    language plpgsql security definer set search_path = public, pg_temp as $$
declare
    sent sent_emails;
begin
    perform current_admin();
    select * into sent from sent_emails where company_id = current_company() and id = p_id for update;
    if not found or sent.mistake_at is null then
        return;
    end if;
    perform refuse_old_revision(p_marks, sent.marks);
    if sent.email is null then
        raise exception 'its address was erased'
            using errcode = 'check_violation', constraint = 'address_erased';
    end if;
    update sent_emails set mistake_by = null, mistake_at = null, marks = marks + 1
        where company_id = current_company() and id = p_id;
    perform log_admin('said that an email was right', jsonb_build_object('email_id', p_id));
end $$;
revoke execute on function mark_email_mistake, take_back_email_mistake from public;
grant execute on function mark_email_mistake, take_back_email_mistake to open_fatura_app;

reset role;
revoke create on schema public from open_fatura_access;

create or replace function tables_version() returns bigint language sql immutable as 'select 55::bigint';
