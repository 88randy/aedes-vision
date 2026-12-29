-- Versions of the phone app. The development team uploads each one and says which phones receive it.

create table app_version (
    id uuid primary key,
    name text not null check (length(name) between 1 and 40),
    -- What Android compares. A phone only accepts a higher one.
    code bigint not null unique check (code > 0),
    certificate bytea not null check (length(certificate) = 32),
    sha256 bytea not null check (length(sha256) = 32),
    size bigint not null check (size > 0),
    notes text not null default '' check (length(notes) <= 1000),
    is_for_everyone boolean not null default false,
    is_required boolean not null default false,
    -- No phone receives it any more. The ones that have it keep it.
    stopped_at timestamptz,
    created_by uuid not null references app_user,
    created_at timestamptz not null default now()
);

create table app_version_target (
    version_id uuid not null references app_version,
    client_id uuid references organization,
    device_id uuid references device,
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    check (num_nonnulls(client_id, device_id) = 1),
    unique nulls not distinct (version_id, client_id, device_id)
);

-- They belong to no organization, so only the functions below touch them.
alter table app_version enable row level security;
alter table app_version_target enable row level security;

-- What each phone says about itself.
alter table device add app_name text check (length(app_name) <= 40);
alter table device add app_code bigint;
-- Why the version it was sent could not be installed.
alter table device add app_problem text check (length(app_problem) <= 40);
grant update (app_name, app_code, app_problem) on device to aedes_app;

create function publish_app_version(p_id uuid, p_name text, p_code bigint, p_certificate bytea, p_sha256 bytea,
                                    p_size bigint) returns text
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    perform pg_advisory_xact_lock(4, 0);
    if not is_developer(app_user_id()) then
        return 'forbidden';
    elsif exists (select 1 from app_version where code >= p_code) then
        return 'old_app';
    -- A phone with one signature refuses every other. A stopped version does not count, in case the first was wrong.
    elsif exists (select 1 from app_version where stopped_at is null and certificate <> p_certificate) then
        return 'other_signature';
    end if;
    insert into app_version (id, name, code, certificate, sha256, size, created_by)
    values (p_id, p_name, p_code, p_certificate, p_sha256, p_size, app_user_id());
    return 'published';
end $$;

create function change_app_version(p_id uuid, p_notes text, p_is_required boolean, p_is_stopped boolean) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    update app_version set notes = p_notes, is_required = p_is_required,
        stopped_at = case when p_is_stopped then coalesce(stopped_at, now()) end
    where id = p_id;
    return found;
end $$;

-- To one phone, to every phone of an organization, or to all of them when both are null.
create function send_app_version(p_id uuid, p_client uuid, p_device uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not is_developer(app_user_id()) or not exists (select 1 from app_version where id = p_id and stopped_at is null)
        or (p_client is not null and not exists (select 1 from organization where organization_id = p_client))
        or (p_device is not null and not exists (select 1 from device where id = p_device and revoked_at is null))
    then
        return false;
    end if;
    if p_client is null and p_device is null then
        update app_version set is_for_everyone = true where id = p_id;
    else
        insert into app_version_target (version_id, client_id, device_id, created_by)
        values (p_id, p_client, p_device, app_user_id()) on conflict do nothing;
    end if;
    return true;
end $$;

create function is_app_version_for(p_version uuid, p_organization uuid, p_device uuid) returns boolean
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select exists (select 1 from app_version v where v.id = p_version and v.stopped_at is null
                       and (v.is_for_everyone or exists (
                               select 1 from app_version_target t
                               where t.version_id = v.id and (t.client_id = p_organization or t.device_id = p_device))));
    end;

-- The newest one for a phone. It is required when any of the ones it skipped was.
create function next_app_version(p_organization uuid, p_device uuid, p_code bigint)
    returns table (id uuid, name text, code bigint, notes text, size bigint, sha256 bytea, is_required boolean)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select v.id, v.name, v.code, v.notes, v.size, v.sha256, bool_or(v.is_required) over ()
        from app_version v
        where v.code > p_code and is_app_version_for(v.id, p_organization, p_device)
        order by v.code desc limit 1;
    end;

-- The one that a new phone installs, before it belongs to anyone.
create function first_app_version() returns table (id uuid, name text)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select v.id, v.name from app_version v where v.is_for_everyone and v.stopped_at is null
        order by v.code desc limit 1;
    end;

create function developer_phones()
    returns table (id uuid, client_id uuid, client_name text, name text, app_name text, app_code bigint,
                   app_problem text, last_seen_at timestamptz)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select d.id, o.organization_id, o.name, d.name, d.app_name, d.app_code, d.app_problem, d.last_seen_at
        from device d join organization o on o.organization_id = d.organization_id
        where d.connected_at is not null and d.revoked_at is null and is_developer(app_user_id())
        order by o.name, d.name, d.id;
    end;

-- A stopped version still tells which phones have it.
create function developer_app_versions()
    returns table (id uuid, name text, code bigint, notes text, size bigint, created_at timestamptz,
                   is_for_everyone boolean, is_required boolean, stopped_at timestamptz, sent_to uuid[], installed uuid[])
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select v.id, v.name, v.code, v.notes, v.size, v.created_at, v.is_for_everyone, v.is_required, v.stopped_at,
               array(select p.id from developer_phones() p where v.is_for_everyone or exists (
                         select 1 from app_version_target t
                         where t.version_id = v.id and (t.client_id = p.client_id or t.device_id = p.id))),
               array(select p.id from developer_phones() p where p.app_code >= v.code)
        from app_version v where is_developer(app_user_id()) order by v.code desc;
    end;

do $$
declare f text;
begin
    foreach f in array array[
        'publish_app_version(uuid, text, bigint, bytea, bytea, bigint)',
        'change_app_version(uuid, text, boolean, boolean)', 'send_app_version(uuid, uuid, uuid)',
        'is_app_version_for(uuid, uuid, uuid)', 'next_app_version(uuid, uuid, bigint)', 'first_app_version()',
        'developer_phones()', 'developer_app_versions()'
    ] loop
        execute format('revoke all on function %s from public', f);
        execute format('grant execute on function %s to aedes_app', f);
    end loop;
end $$;
