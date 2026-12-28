-- Invitations and account recovery. A link works once, for one organization.

create table access_link (
    id uuid primary key,
    organization_id uuid not null references organization,
    kind text not null check (kind in ('invitation', 'recovery')),
    token_hash bytea not null unique check (length(token_hash) = 32),
    email text not null,
    display_name text not null,
    role member_role not null,
    center_ids uuid[] not null default '{}',
    -- The account to recover. Invitations have none.
    user_id uuid references app_user check ((kind = 'recovery') = (user_id is not null)),
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null,
    used_at timestamptz,
    cancelled_at timestamptz
);
create index access_link_organization on access_link (organization_id, created_at);

alter table access_link enable row level security, force row level security;
create policy tenant on access_link
    using (organization_id = app_organization_id());

grant select, insert on access_link to aedes_app;
grant update (used_at, cancelled_at) on access_link to aedes_app;

-- Creating an account: only for the person the transaction acts as.
create policy create_self on app_user for insert with check (id = app_user_id());
grant insert on app_user, user_credential to aedes_app;

grant update (name, is_active) on center to aedes_app;
grant insert, update (role, is_active) on membership to aedes_app;
-- Assigned centers are a setting, not a record, so they are replaced.
grant delete on membership_center to aedes_app;

-- Unlike auth_user_id, it includes deactivated accounts: their email is still taken.
create function auth_account_id(p_email text) returns uuid
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select id from app_user where email = p_email;
    end;
revoke all on function auth_account_id(text) from public;
grant execute on function auth_account_id(text) to aedes_app;
