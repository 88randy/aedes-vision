-- Links that a person asks for when they forget the password. They change only the password: the second factor stays.

create table password_reset (
    token_hash bytea primary key check (length(token_hash) = 32),
    user_id uuid not null references app_user,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null default now() + interval '30 minutes',
    used_at timestamptz
);
create index password_reset_by_user on password_reset (user_id, created_at);

-- Only the functions below touch it.
alter table password_reset enable row level security;

alter table login_attempt drop constraint login_attempt_kind_check;
alter table login_attempt add constraint login_attempt_kind_check check (kind in ('password', 'totp', 'recovery'));

-- Gives the name of the person when there is someone to write to. At most three links in an hour.
create function start_password_reset(p_email text, p_token_hash bytea) returns text
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
declare person record;
begin
    select id, display_name into person from app_user where email = lower(trim(p_email)) and is_active for update;
    if not found then
        return null;
    end if;
    delete from password_reset where user_id = person.id and created_at < now() - interval '1 day';
    if (select count(*) from password_reset
        where user_id = person.id and created_at > now() - interval '1 hour') >= 3 then
        return null;
    end if;
    insert into password_reset (token_hash, user_id) values (p_token_hash, person.id);
    return person.display_name;
end $$;

create function find_password_reset(p_token_hash bytea) returns table (email text, display_name text)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select u.email, u.display_name from password_reset r join app_user u on u.id = r.user_id
        where r.token_hash = p_token_hash and r.used_at is null and r.expires_at > now() and u.is_active;
    end;

create function use_password_reset(p_token_hash bytea) returns uuid
    language sql volatile security definer set search_path = pg_catalog, public
    begin atomic
        update password_reset r set used_at = now() from app_user u
        where r.token_hash = p_token_hash and r.used_at is null and r.expires_at > now()
          and u.id = r.user_id and u.is_active
        returning r.user_id;
    end;

-- A password that changes, however it happens, ends the links that were waiting.
create function end_password_resets() returns trigger
    language plpgsql security definer set search_path = pg_catalog, public as $$
begin
    update password_reset set used_at = now() where user_id = new.user_id and used_at is null;
    return null;
end $$;
create trigger password_changed after update of password_hash on user_credential
    for each row execute function end_password_resets();

revoke all on function start_password_reset(text, bytea), find_password_reset(bytea), use_password_reset(bytea),
    end_password_resets() from public;
grant execute on function start_password_reset(text, bytea), find_password_reset(bytea), use_password_reset(bytea)
    to aedes_app;
