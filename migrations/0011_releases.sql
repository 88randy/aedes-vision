-- Mosquitoes: the lots that were raised, where each release is planned, and what was released.

create type mosquito_sex as enum ('both', 'males', 'females');

create table mosquito_lot (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    code text not null check (code ~ '^M-[0-9]{6,}$'),
    sex mosquito_sex not null,
    strain text check (length(trim(strain)) between 1 and 60),
    emerged_on date not null,
    quantity integer not null check (quantity between 1 and 10000000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    -- Closing says what happened to the mosquitoes that were not released.
    closed_at timestamptz,
    closed_by uuid,
    close_reason text check (length(trim(close_reason)) between 3 and 300),
    unique (organization_id, id),
    unique (organization_id, code),
    check ((closed_at is null) = (closed_by is null) and (closed_at is null) = (close_reason is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, closed_by) references membership (organization_id, id)
);
create index mosquito_lot_by_center on mosquito_lot (organization_id, center_id);

alter table organization add column next_mosquito_lot integer not null default 1;
grant update (next_mosquito_lot) on organization to aedes_app;

alter table release_point add unique (organization_id, center_id, id);

create table release_plan (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    point_id uuid not null,
    membership_id uuid not null,
    due_on date not null,
    quantity integer not null check (quantity between 1 and 1000000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    cancelled_at timestamptz,
    unique (organization_id, id),
    foreign key (organization_id, center_id, point_id) references release_point (organization_id, center_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create unique index release_plan_once on release_plan (point_id, due_on) where cancelled_at is null;
create index release_plan_by_center on release_plan (organization_id, center_id, due_on) where cancelled_at is null;
create index release_plan_by_person on release_plan (membership_id, due_on) where cancelled_at is null;

create type release_skip as enum ('no_access', 'weather', 'dead', 'unsafe');

-- Its identifier comes from the phone. Someone who could not release says why instead of a quantity.
create table release (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    point_id uuid not null,
    plan_id uuid,
    workday_id uuid not null,
    device_id uuid not null,
    membership_id uuid not null,
    lot_id uuid,
    quantity integer check (quantity between 1 and 1000000),
    skipped release_skip,
    latitude double precision check (latitude between -90 and 90),
    longitude double precision check (longitude between -180 and 180),
    accuracy_m real check (accuracy_m >= 0),
    device_time timestamptz not null,
    clock_offset_s integer not null,
    happened_at timestamptz not null,
    distance_m double precision,
    received_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    unique (organization_id, id),
    check ((lot_id is null) = (quantity is null) and (quantity is null) = (skipped is not null)),
    check ((latitude is null) = (longitude is null)),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, center_id, point_id) references release_point (organization_id, center_id, id),
    foreign key (organization_id, plan_id) references release_plan (organization_id, id),
    foreign key (organization_id, workday_id) references workday (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, lot_id) references mosquito_lot (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index release_by_center on release (organization_id, center_id, happened_at);
create index release_by_plan on release (plan_id);
create index release_by_lot on release (lot_id);
create index release_by_workday on release (workday_id);

create function release_arrives() returns trigger language plpgsql as $$
begin
    new.happened_at := new.device_time - make_interval(secs => new.clock_offset_s);
    new.distance_m := (select distance_m(new.latitude, new.longitude, p.latitude, p.longitude)
                       from release_point p where p.id = new.point_id);
    return new;
end $$;
create trigger release_arrives before insert on release for each row execute function release_arrives();

do $$
declare t text;
begin
    foreach t in array array['mosquito_lot', 'release_plan', 'release'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on mosquito_lot, release_plan, release to aedes_app;
grant update (closed_at, closed_by, close_reason) on mosquito_lot to aedes_app;
grant update (cancelled_at) on release_plan to aedes_app;
grant update (voided_at, voided_by, void_reason) on release to aedes_app;

-- Everywhere someone worked in a workday. A route is shown only to who can see all of it.
create view field_work with (security_invoker = true) as
    select workday_id, center_id, device_time from visit
    union all
    select workday_id, center_id, device_time from release;
grant select on field_work to aedes_app;
