-- Motorcycles: who has each one, its services and its fuel. Money is kept in cents and fuel in milliliters.

create table motorcycle (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    plate text not null check (plate ~ '^[A-Z0-9-]{1,20}$'),
    name text not null check (length(trim(name)) between 1 and 120),
    -- When it was registered. The first service is counted from here.
    first_odometer integer not null check (first_odometer between 0 and 999999),
    registered_on date not null,
    service_km integer check (service_km between 100 and 100000),
    service_days integer check (service_days between 7 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    retired_at timestamptz,
    retired_by uuid,
    retire_reason text check (length(trim(retire_reason)) between 3 and 300),
    unique (organization_id, id),
    unique (organization_id, plate),
    check ((retired_at is null) = (retired_by is null) and (retired_at is null) = (retire_reason is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, retired_by) references membership (organization_id, id)
);
create index motorcycle_by_center on motorcycle (organization_id, center_id);

-- The paper someone signs to be responsible for a motorcycle.
create table motorcycle_loan (
    id uuid primary key,
    organization_id uuid not null references organization,
    motorcycle_id uuid not null,
    folio integer not null check (folio > 0),
    membership_id uuid not null,
    given_at timestamptz not null default now(),
    given_by uuid not null,
    given_odometer integer not null check (given_odometer between 0 and 999999),
    given_note text check (length(trim(given_note)) between 3 and 1000),
    returned_at timestamptz,
    returned_by uuid,
    returned_odometer integer check (returned_odometer between 0 and 999999),
    returned_note text check (length(trim(returned_note)) between 3 and 1000),
    unique (organization_id, id),
    unique (organization_id, folio),
    check ((returned_at is null) = (returned_by is null) and (returned_at is null) = (returned_odometer is null)),
    foreign key (organization_id, motorcycle_id) references motorcycle (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, given_by) references membership (organization_id, id),
    foreign key (organization_id, returned_by) references membership (organization_id, id)
);
create unique index motorcycle_loan_once on motorcycle_loan (motorcycle_id) where returned_at is null;
create index motorcycle_loan_by_motorcycle on motorcycle_loan (motorcycle_id, given_at);
create index motorcycle_loan_by_person on motorcycle_loan (membership_id);

create type motorcycle_service_kind as enum ('maintenance', 'repair');

create table motorcycle_service (
    id uuid primary key,
    organization_id uuid not null references organization,
    motorcycle_id uuid not null,
    kind motorcycle_service_kind not null,
    done_on date not null,
    odometer integer not null check (odometer between 0 and 999999),
    cost_cents integer check (cost_cents between 0 and 100000000),
    note text not null check (length(trim(note)) between 3 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    unique (organization_id, id),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, motorcycle_id) references motorcycle (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index motorcycle_service_by_motorcycle on motorcycle_service (motorcycle_id, done_on);

create table fuel_load (
    id uuid primary key,
    organization_id uuid not null references organization,
    motorcycle_id uuid not null,
    membership_id uuid not null,
    -- Missing when it was written on the web.
    device_id uuid,
    milliliters integer not null check (milliliters between 1 and 100000),
    cost_cents integer not null check (cost_cents between 0 and 10000000),
    odometer integer not null check (odometer between 0 and 999999),
    is_full boolean not null,
    happened_at timestamptz not null,
    received_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    unique (organization_id, id),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, motorcycle_id) references motorcycle (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index fuel_load_by_motorcycle on fuel_load (motorcycle_id, happened_at);
create index fuel_load_by_person on fuel_load (membership_id, happened_at);

alter table organization add column next_loan integer not null default 1;
grant update (next_loan) on organization to aedes_app;

do $$
declare t text;
begin
    foreach t in array array['motorcycle', 'motorcycle_loan', 'motorcycle_service', 'fuel_load'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on motorcycle, motorcycle_loan, motorcycle_service, fuel_load to aedes_app;
grant update (plate, name, service_km, service_days, retired_at, retired_by, retire_reason) on motorcycle to aedes_app;
grant update (returned_at, returned_by, returned_odometer, returned_note) on motorcycle_loan to aedes_app;
grant update (voided_at, voided_by, void_reason) on motorcycle_service, fuel_load to aedes_app;

-- The highest number of the last day with records, so a wrong one stops mattering with those of another day.
create view motorcycle_now with (security_invoker = true) as
    select m.id, coalesce(last.odometer, m.first_odometer) as odometer
    from motorcycle m
    join organization o on o.organization_id = m.organization_id
    left join lateral (
        select seen.odometer from (
            select (l.given_at at time zone o.time_zone)::date as day, l.given_odometer as odometer
            from motorcycle_loan l where l.motorcycle_id = m.id
            union all
            select (l.returned_at at time zone o.time_zone)::date, l.returned_odometer
            from motorcycle_loan l where l.motorcycle_id = m.id and l.returned_at is not null
            union all
            select s.done_on, s.odometer
            from motorcycle_service s where s.motorcycle_id = m.id and s.voided_at is null
            union all
            select (f.happened_at at time zone o.time_zone)::date, f.odometer
            from fuel_load f where f.motorcycle_id = m.id and f.voided_at is null
        ) seen order by seen.day desc, seen.odometer desc limit 1
    ) last on true;
grant select on motorcycle_now to aedes_app;
