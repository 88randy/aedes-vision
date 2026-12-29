-- The development team: creates organizations with their first admin, and helps when nobody can enter one.
-- Its people are the ones with can_create_organizations. They belong to no organization because of it, so they see
-- names and counts, and never the work inside.

alter table organization add suspended_at timestamptz;
grant update (suspended_at) on organization to aedes_app;

create function is_developer(p_user uuid) returns boolean
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select exists (select 1 from app_user where id = p_user and is_active and can_create_organizations);
    end;

-- A suspended organization keeps everything, and nobody enters or sends until it opens again.
create function is_organization_open(p_id uuid) returns boolean
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select exists (select 1 from organization where organization_id = p_id and suspended_at is null);
    end;

-- The one with three arguments also made its creator an admin. It goes away one version later.
create function create_organization(p_id uuid, p_name text) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    insert into organization (organization_id, name) values (p_id, p_name);
    return true;
end $$;

create function developer_organizations()
    returns table (id uuid, name text, created_at timestamptz, suspended_at timestamptz, admins bigint, people bigint,
                   phones bigint, last_seen_at timestamptz)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select o.organization_id, o.name, o.created_at, o.suspended_at, m.admins, m.people, d.phones, d.last_seen_at
        from organization o,
             lateral (select count(*) filter (where role = 'admin') as admins, count(*) as people
                      from membership where organization_id = o.organization_id and is_active) m,
             lateral (select count(*) as phones, max(last_seen_at) as last_seen_at
                      from device where organization_id = o.organization_id
                                    and connected_at is not null and revoked_at is null) d
        where is_developer(app_user_id())
        order by o.name, o.organization_id;
    end;

-- Someone who joins the team. It belongs to no organization, so only the functions below touch it.
create table developer_invitation (
    id uuid primary key,
    token_hash bytea not null unique check (length(token_hash) = 32),
    email text not null check (email = lower(trim(email))),
    display_name text not null check (length(trim(display_name)) between 1 and 120),
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null default now() + interval '7 days',
    used_at timestamptz,
    cancelled_at timestamptz
);
alter table developer_invitation enable row level security;

create function developers() returns table (id uuid, email text, display_name text)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select u.id, u.email, u.display_name from app_user u
        where u.is_active and u.can_create_organizations and is_developer(app_user_id()) order by u.display_name;
    end;

create function developer_invitations() returns table (id uuid, email text, display_name text)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select i.id, i.email, i.display_name from developer_invitation i
        where i.used_at is null and i.cancelled_at is null and i.expires_at > now()
          and is_developer(i.created_by) and is_developer(app_user_id())
        order by i.created_at desc;
    end;

-- Changes to the team happen one at a time, and who asks is checked after waiting.
create function lock_developers() returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    perform pg_advisory_xact_lock(3, 0);
    return is_developer(app_user_id());
end $$;

-- An account that exists joins at once. Anyone else needs the link.
create function invite_developer(p_id uuid, p_token_hash bytea, p_email text, p_name text) returns text
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
declare
    account app_user;
begin
    if not lock_developers() then
        return 'forbidden';
    end if;
    update developer_invitation set cancelled_at = now()
    where email = p_email and used_at is null and cancelled_at is null;
    select * into account from app_user where email = p_email;
    if account.can_create_organizations then
        return 'already';
    elsif account.id is not null then
        update app_user set can_create_organizations = true where id = account.id;
        return 'joined';
    end if;
    insert into developer_invitation (id, token_hash, email, display_name, created_by)
    values (p_id, p_token_hash, p_email, p_name, app_user_id());
    return 'invited';
end $$;

create function cancel_developer_invitation(p_id uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not lock_developers() then
        return false;
    end if;
    update developer_invitation set cancelled_at = now() where id = p_id and used_at is null and cancelled_at is null;
    return found;
end $$;

-- Nobody removes themselves, so someone always remains.
create function remove_developer(p_user uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not lock_developers() or p_user = app_user_id() then
        return false;
    end if;
    update app_user set can_create_organizations = false where id = p_user and can_create_organizations;
    return found;
end $$;

create function find_developer_invitation(p_token_hash bytea) returns table (email text, display_name text)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select i.email, i.display_name from developer_invitation i
        where i.token_hash = p_token_hash and i.used_at is null and i.cancelled_at is null and i.expires_at > now()
          and is_developer(i.created_by);
    end;

create function accept_developer_invitation(p_token_hash bytea) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    perform pg_advisory_xact_lock(3, 0);
    update developer_invitation i set used_at = now() from app_user u
    where i.token_hash = p_token_hash and i.used_at is null and i.cancelled_at is null and i.expires_at > now()
      and is_developer(i.created_by) and u.id = app_user_id() and u.email = i.email;
    if not found then
        return false;
    end if;
    update app_user set can_create_organizations = true where id = app_user_id();
    return true;
end $$;

do $$
declare f text;
begin
    foreach f in array array[
        'is_developer(uuid)', 'is_organization_open(uuid)', 'create_organization(uuid, text)',
        'developer_organizations()', 'developers()', 'developer_invitations()', 'lock_developers()',
        'invite_developer(uuid, bytea, text, text)', 'cancel_developer_invitation(uuid)', 'remove_developer(uuid)',
        'find_developer_invitation(bytea)', 'accept_developer_invitation(bytea)'
    ] loop
        execute format('revoke all on function %s from public', f);
        execute format('grant execute on function %s to aedes_app', f);
    end loop;
end $$;
