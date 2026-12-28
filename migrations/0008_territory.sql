-- Quadrants, their blocks, and where mosquitoes are released.

create type area_kind as enum ('quadrant', 'block');

create table area (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    kind area_kind not null,
    quadrant_id uuid,
    code text not null check (code ~ '^[A-Z0-9-]{1,20}$'),
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, kind, code),
    unique (organization_id, center_id, id),
    check ((kind = 'block') = (quadrant_id is not null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, center_id, quadrant_id) references area (organization_id, center_id, id)
);
create index area_by_quadrant on area (quadrant_id);

-- A shape is never edited. Correcting, retiring and restoring an area add a version.
create table area_version (
    organization_id uuid not null references organization,
    area_id uuid not null,
    revision integer not null check (revision > 0),
    -- GeoJSON coordinates of a polygon.
    shape jsonb not null check (jsonb_typeof(shape) = 'array'),
    area_m2 double precision not null check (area_m2 > 0),
    perimeter_m double precision not null check (perimeter_m > 0),
    is_active boolean not null default true,
    reason text check (length(trim(reason)) between 1 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    primary key (area_id, revision),
    check (is_active or reason is not null),
    foreign key (organization_id, area_id) references area (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);

create table release_point (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    quadrant_id uuid not null,
    code text not null check (code ~ '^[A-Z0-9-]{1,20}$'),
    latitude double precision not null check (latitude between -90 and 90),
    longitude double precision not null check (longitude between -180 and 180),
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code),
    foreign key (organization_id, center_id, quadrant_id) references area (organization_id, center_id, id)
);
create index release_point_by_quadrant on release_point (quadrant_id);

-- Points imported before there were blocks have none.
alter table sampling_point
    add column block_id uuid,
    add foreign key (organization_id, center_id, block_id) references area (organization_id, center_id, id);
create index sampling_point_by_block on sampling_point (block_id);

create type spot_event as enum ('created', 'moved', 'kept', 'retired', 'restored');

-- What happened to each point on the map, and why.
create table spot_change (
    id uuid primary key,
    organization_id uuid not null references organization,
    sampling_point_id uuid,
    release_point_id uuid,
    event spot_event not null,
    latitude double precision not null,
    longitude double precision not null,
    reason text check (length(trim(reason)) between 1 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    check (num_nonnulls(sampling_point_id, release_point_id) = 1),
    foreign key (organization_id, sampling_point_id) references sampling_point (organization_id, id),
    foreign key (organization_id, release_point_id) references release_point (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index spot_change_by_sampling on spot_change (sampling_point_id, created_at);
create index spot_change_by_release on spot_change (release_point_id, created_at);

alter table area enable row level security, force row level security;
create policy tenant on area using (organization_id = app_organization_id());
alter table area_version enable row level security, force row level security;
create policy tenant on area_version using (organization_id = app_organization_id());
alter table release_point enable row level security, force row level security;
create policy tenant on release_point using (organization_id = app_organization_id());
alter table spot_change enable row level security, force row level security;
create policy tenant on spot_change using (organization_id = app_organization_id());

grant select, insert on area, area_version, release_point, spot_change to aedes_app;
grant update (quadrant_id, latitude, longitude, is_active) on release_point to aedes_app;
grant update (block_id) on sampling_point to aedes_app;

-- The latest version of each area.
create view area_now with (security_invoker = true) as
    select a.id, a.organization_id, a.center_id, a.kind, a.quadrant_id, a.code,
           v.revision, v.is_active, v.shape, v.area_m2, v.perimeter_m
    from area a
    join lateral (select * from area_version v where v.area_id = a.id order by revision desc limit 1) v on true;
grant select on area_now to aedes_app;
