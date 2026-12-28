-- Access, organizations and isolation.
--
-- The server connects as aedes_app, which owns nothing and cannot bypass policies.
-- Every request sets app.user_id and app.organization_id for its transaction only.

do $$ begin
    create role aedes_app nologin nosuperuser nobypassrls;
exception when duplicate_object or unique_violation then null;
end $$;

grant usage on schema public to aedes_app;

create function app_organization_id() returns uuid language sql stable
    return nullif(current_setting('app.organization_id', true), '')::uuid;

create function app_user_id() returns uuid language sql stable
    return nullif(current_setting('app.user_id', true), '')::uuid;

create type member_role as enum ('field', 'lab', 'supervisor', 'admin');

-- Organization tables

create table organization (
    organization_id uuid primary key,
    name text not null check (length(trim(name)) between 1 and 120),
    time_zone text not null default 'America/Mexico_City',
    created_at timestamptz not null default now()
);

create table center (
    id uuid primary key,
    organization_id uuid not null references organization,
    code text not null check (code ~ '^[A-Z0-9-]{1,20}$'),
    name text not null check (length(trim(name)) between 1 and 120),
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code)
);

-- People. One person can belong to several organizations.

create table app_user (
    id uuid primary key,
    email text not null unique check (email = lower(trim(email)) and email like '%_@_%'),
    display_name text not null check (length(trim(display_name)) between 1 and 120),
    is_active boolean not null default true,
    created_at timestamptz not null default now()
);

create table user_credential (
    user_id uuid primary key references app_user,
    password_hash text not null,
    totp_secret bytea,
    totp_confirmed_at timestamptz,
    totp_last_step bigint not null default 0
);

create table membership (
    id uuid primary key,
    organization_id uuid not null references organization,
    user_id uuid not null references app_user,
    role member_role not null,
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, user_id)
);
create index membership_by_user on membership (user_id);

create table membership_center (
    organization_id uuid not null,
    membership_id uuid not null,
    center_id uuid not null,
    primary key (membership_id, center_id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, center_id) references center (organization_id, id)
);

create table session (
    token_hash bytea primary key check (length(token_hash) = 32),
    user_id uuid not null references app_user,
    active_organization uuid references organization,
    mfa_verified_at timestamptz,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    revoked_at timestamptz
);
create index session_by_user on session (user_id);

create table login_attempt (
    id uuid primary key,
    kind text not null check (kind in ('password', 'totp')),
    subject text not null,
    ip inet not null,
    outcome text not null default 'failed' check (outcome in ('failed', 'succeeded')),
    attempted_at timestamptz not null default now()
);
create index login_attempt_subject on login_attempt (kind, subject, attempted_at);
create index login_attempt_ip on login_attempt (ip, attempted_at);
create index login_attempt_age on login_attempt (attempted_at);

create table audit_event (
    id uuid primary key,
    organization_id uuid references organization,
    actor_id uuid references app_user,
    action text not null,
    detail jsonb not null default '{}',
    created_at timestamptz not null default now()
);
create index audit_event_organization on audit_event (organization_id, created_at);

-- Policies

alter table organization enable row level security, force row level security;
create policy tenant on organization
    using (organization_id = app_organization_id());
-- Before choosing an organization, a person sees the ones they belong to.
create policy own_organizations on organization for select
    using (app_organization_id() is null and exists (select 1 from membership m
                   where m.organization_id = organization.organization_id
                     and m.user_id = app_user_id() and m.is_active));

alter table center enable row level security, force row level security;
create policy tenant on center
    using (organization_id = app_organization_id());

alter table membership enable row level security, force row level security;
create policy tenant on membership
    using (organization_id = app_organization_id());
create policy own_memberships on membership for select
    using (app_organization_id() is null and user_id = app_user_id());

alter table membership_center enable row level security, force row level security;
create policy tenant on membership_center
    using (organization_id = app_organization_id());

alter table audit_event enable row level security, force row level security;
create policy tenant on audit_event
    using (organization_id = app_organization_id());
create policy own_sign_in on audit_event for insert
    with check (organization_id is null and actor_id = app_user_id());

-- Not forced: the two lookup functions below run as the owner.
alter table app_user enable row level security;
create policy self_or_colleague on app_user for select
    using (id = app_user_id()
           or exists (select 1 from membership m
                      where m.user_id = app_user.id and m.organization_id = app_organization_id()));

alter table user_credential enable row level security;
create policy self on user_credential using (user_id = app_user_id());

alter table session enable row level security;
create policy self on session using (user_id = app_user_id());

-- Emails and addresses of every organization: only the two functions below touch it.
alter table login_attempt enable row level security;

create function login_attempt_start(p_id uuid, p_kind text, p_subject text, p_ip inet) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
declare
    known_place boolean;
    by_both int;
    by_person int;
    by_address int;
begin
    -- Attempts for the same person or address wait for each other, so none is missed.
    perform pg_advisory_xact_lock(1, hashtext(p_kind || p_subject));
    perform pg_advisory_xact_lock(2, hashtext(host(p_ip)));

    delete from login_attempt where id in (
        select id from login_attempt where attempted_at < now() - interval '30 days'
        limit 100 for update skip locked);

    select exists (select 1 from login_attempt
                   where kind = p_kind and subject = p_subject and ip = p_ip and outcome = 'succeeded')
        into known_place;
    select count(*) filter (where ip = p_ip and attempted_at > coalesce(
               (select max(attempted_at) from login_attempt
                where kind = p_kind and subject = p_subject and ip = p_ip and outcome = 'succeeded'), '-infinity')),
           count(*)
        into by_both, by_person
        from login_attempt
        where kind = p_kind and subject = p_subject and outcome = 'failed'
          and attempted_at > now() - interval '15 minutes';
    select count(*) into by_address
        from login_attempt
        where ip = p_ip and outcome = 'failed' and attempted_at > now() - interval '15 minutes';

    -- Where the person already signed in, attempts from other places do not lock them out.
    if by_both >= 5 or by_address >= 100 or (by_person >= 50 and not known_place) then
        return false;
    end if;
    -- Stored as failed until it succeeds.
    insert into login_attempt (id, kind, subject, ip) values (p_id, p_kind, p_subject, p_ip);
    return true;
end $$;

create function login_attempt_succeed(p_id uuid) returns void
    language sql volatile security definer set search_path = pg_catalog, public
    begin atomic
        update login_attempt set outcome = 'succeeded' where id = p_id;
    end;

revoke all on function login_attempt_start(uuid, text, text, inet), login_attempt_succeed(uuid) from public;
grant execute on function login_attempt_start(uuid, text, text, inet), login_attempt_succeed(uuid) to aedes_app;

-- The only two lookups possible before knowing who is asking.

create function auth_user_id(p_email text) returns uuid
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select id from app_user where email = lower(trim(p_email)) and is_active;
    end;

create function auth_session_user(p_token_hash bytea) returns uuid
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select s.user_id from session s join app_user u on u.id = s.user_id
        where s.token_hash = p_token_hash and s.revoked_at is null
          and s.expires_at > now() and u.is_active;
    end;

revoke all on function auth_user_id(text), auth_session_user(bytea) from public;
grant execute on function auth_user_id(text), auth_session_user(bytea) to aedes_app;

-- Least privilege. Nothing can be deleted.

grant select on organization, center, membership, membership_center, app_user to aedes_app;
grant insert on center to aedes_app;
grant insert on membership_center to aedes_app;
grant select, insert on audit_event to aedes_app;
grant select, update on user_credential to aedes_app;
grant select, insert, update on session to aedes_app;
