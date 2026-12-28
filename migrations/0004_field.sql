-- Phones, workdays and visits.

create type location_mode as enum ('visits', 'full');
create type visit_result as enum ('collected', 'closed', 'damaged');

-- A phone works for one person. Connecting it needs a code shown once to the admin.
create table device (
    id uuid primary key,
    organization_id uuid not null references organization,
    membership_id uuid not null,
    name text not null check (length(trim(name)) between 1 and 120),
    location_mode location_mode not null,
    code_hash bytea not null unique check (length(code_hash) = 32),
    code_expires_at timestamptz not null,
    token_hash bytea unique check (length(token_hash) = 32),
    connected_at timestamptz,
    last_seen_at timestamptz,
    revoked_at timestamptz,
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    check ((token_hash is null) = (connected_at is null))
);
create index device_by_person on device (membership_id);

-- Identifiers of the records below come from the phone, so sending them twice changes nothing.

create table workday (
    id uuid primary key,
    organization_id uuid not null references organization,
    device_id uuid not null,
    membership_id uuid not null,
    started_at timestamptz not null,
    ended_at timestamptz check (ended_at >= started_at),
    received_at timestamptz not null default now(),
    unique (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id)
);
create index workday_by_person on workday (membership_id, started_at);

create table visit (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    point_id uuid not null,
    assignment_id uuid,
    workday_id uuid not null,
    device_id uuid not null,
    membership_id uuid not null,
    result visit_result not null,
    has_eggs boolean,
    bag_code text check (bag_code ~ '^[A-Z0-9-]{1,20}$'),
    latitude double precision check (latitude between -90 and 90),
    longitude double precision check (longitude between -180 and 180),
    accuracy_m real check (accuracy_m >= 0),
    device_time timestamptz not null,
    -- How far the phone clock was from the server when it sent this.
    clock_offset_s integer not null,
    received_at timestamptz not null default now(),
    voided_at timestamptz,
    unique (organization_id, id),
    check ((result = 'collected') = (has_eggs is not null)),
    check ((result = 'collected') = (bag_code is not null)),
    check ((latitude is null) = (longitude is null)),
    foreign key (organization_id, center_id, point_id) references sampling_point (organization_id, center_id, id),
    foreign key (organization_id, assignment_id) references assignment (organization_id, id),
    foreign key (organization_id, workday_id) references workday (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id)
);
-- A bag holds one paddle, so its code finds one visit.
create unique index visit_bag on visit (organization_id, bag_code) where voided_at is null;
create index visit_by_center on visit (organization_id, center_id, device_time);
create index visit_by_point on visit (point_id, device_time);
create index visit_by_assignment on visit (assignment_id);

create table track_point (
    organization_id uuid not null references organization,
    workday_id uuid not null,
    recorded_at timestamptz not null,
    latitude double precision not null check (latitude between -90 and 90),
    longitude double precision not null check (longitude between -180 and 180),
    accuracy_m real check (accuracy_m >= 0),
    primary key (workday_id, recorded_at),
    foreign key (organization_id, workday_id) references workday (organization_id, id)
);

do $$
declare t text;
begin
    foreach t in array array['device', 'workday', 'visit', 'track_point'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on device, workday, visit, track_point to aedes_app;
grant update (location_mode, token_hash, connected_at, last_seen_at, revoked_at) on device to aedes_app;
grant update (ended_at) on workday to aedes_app;
-- A route is deleted when it goes past its workday or gets old. Nothing else is ever deleted.
grant delete on track_point to aedes_app;

-- Lookups before knowing which organization is asking, like the ones for people.

create function auth_device_code(p_hash bytea) returns table (device_id uuid, organization_id uuid, membership_id uuid, user_id uuid)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select d.id, d.organization_id, m.id, m.user_id
        from device d join membership m on m.id = d.membership_id join app_user u on u.id = m.user_id
        where d.code_hash = p_hash and d.connected_at is null and d.code_expires_at > now()
          and d.revoked_at is null and m.is_active and m.role = 'field' and u.is_active;
    end;

create function auth_device(p_hash bytea)
    returns table (device_id uuid, organization_id uuid, membership_id uuid, user_id uuid, location_mode location_mode)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select d.id, d.organization_id, m.id, m.user_id, d.location_mode
        from device d join membership m on m.id = d.membership_id join app_user u on u.id = m.user_id
        where d.token_hash = p_hash and d.revoked_at is null
          and m.is_active and m.role = 'field' and u.is_active;
    end;

revoke all on function auth_device_code(bytea), auth_device(bytea) from public;
grant execute on function auth_device_code(bytea), auth_device(bytea) to aedes_app;

-- Labels for bags are printed in advance, so every number is given once.
alter table organization add column next_bag integer not null default 1;
grant update (next_bag) on organization to aedes_app;
