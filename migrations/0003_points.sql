-- Points with their ovitrap, and who visits them each day.

create table sampling_point (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    -- Printed as the QR code of the ovitrap.
    code text not null check (code ~ '^[A-Z0-9-]{1,20}$'),
    name text not null check (length(trim(name)) between 1 and 120),
    latitude double precision not null check (latitude between -90 and 90),
    longitude double precision not null check (longitude between -180 and 180),
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code),
    -- Lets an assignment prove that its center is the one of its point.
    unique (organization_id, center_id, id),
    foreign key (organization_id, center_id) references center (organization_id, id)
);

create table assignment (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    point_id uuid not null,
    membership_id uuid not null,
    due_on date not null,
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    cancelled_at timestamptz,
    unique (organization_id, id),
    foreign key (organization_id, center_id, point_id) references sampling_point (organization_id, center_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id)
);
-- One visit per point and day, however many people assign at once.
create unique index assignment_once on assignment (point_id, due_on) where cancelled_at is null;
create index assignment_by_center on assignment (organization_id, center_id, due_on) where cancelled_at is null;
create index assignment_by_person on assignment (membership_id, due_on) where cancelled_at is null;

alter table sampling_point enable row level security, force row level security;
create policy tenant on sampling_point using (organization_id = app_organization_id());
alter table assignment enable row level security, force row level security;
create policy tenant on assignment using (organization_id = app_organization_id());

grant select, insert on sampling_point, assignment to aedes_app;
grant update (name, latitude, longitude, is_active) on sampling_point to aedes_app;
grant update (cancelled_at) on assignment to aedes_app;

-- Today where the organization works, not where the server runs.
create function app_today() returns date language sql stable
    return (now() at time zone (select time_zone from organization where organization_id = app_organization_id()))::date;
