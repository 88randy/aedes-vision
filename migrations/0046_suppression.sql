-- Suppression programmes: males are released so that wild eggs do not hatch. What a replacement programme
-- reports (prevalence of Wolbachia, establishment) says nothing here, and the other way round.

create type release_strategy as enum ('replacement', 'suppression', 'both');
create type mosquito_species as enum ('aedes_aegypti', 'aedes_albopictus', 'other', 'unknown');

-- What each center does with what it releases. Existing centers release capsules of eggs.
alter table center add column strategy release_strategy not null default 'replacement';
grant update (strategy) on center to aedes_app;

-- Of the eggs of a count, the ones that hatched. Empty where the lab did not do that step: it is never a zero.
alter table egg_count add column hatched integer check (hatched >= 0);
alter table egg_count add constraint egg_count_hatched_fits check (hatched is null or hatched <= cardinality(mark_x));
grant update (hatched) on egg_count to aedes_app;

-- A trap that catches adult mosquitoes. It has no paddle and no QR of its own in the field app: the lab
-- records what it caught and for how long it ran.
create table adult_trap (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    area_id uuid,
    code text not null check (code ~ '^[A-Z0-9-]{1,20}$'),
    name text not null check (length(trim(name)) between 1 and 120),
    latitude double precision not null check (latitude between -90 and 90),
    longitude double precision not null check (longitude between -180 and 180),
    is_active boolean not null default true,
    created_by uuid not null,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, area_id) references area (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index adult_trap_by_center on adult_trap (organization_id, center_id);

create table adult_catch (
    id uuid primary key,
    organization_id uuid not null references organization,
    trap_id uuid not null,
    -- When the trap was set and when it was emptied: a catch is read over the hours it ran.
    set_at timestamptz not null,
    collected_at timestamptz not null,
    week_start date not null,
    epi_year smallint not null check (epi_year between 1990 and 2200),
    epi_week smallint not null check (epi_week between 1 and 53),
    species mosquito_species not null,
    females integer not null check (females between 0 and 1000000),
    males integer not null check (males between 0 and 1000000),
    note text check (length(trim(note)) between 1 and 500),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    check (collected_at > set_at),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, trap_id) references adult_trap (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index adult_catch_by_week on adult_catch (organization_id, week_start);
create index adult_catch_by_trap on adult_catch (organization_id, trap_id, collected_at);

-- Males released over a quadrant. A suppression programme releases adults, not capsules of eggs, so this is
-- its own register and never mixes with capsule lots.
create table male_release (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    area_id uuid not null,
    released_on date not null,
    week_start date not null,
    epi_year smallint not null check (epi_year between 1990 and 2200),
    epi_week smallint not null check (epi_week between 1 and 53),
    males integer not null check (males between 1 and 100000000),
    note text check (length(trim(note)) between 1 and 500),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, area_id) references area (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index male_release_by_week on male_release (organization_id, week_start);

do $$
declare t text;
begin
    foreach t in array array['adult_trap', 'adult_catch', 'male_release'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = (select app_organization_id()))', t);
    end loop;
end $$;

grant select, insert on adult_trap, adult_catch, male_release to aedes_app;
grant update (name, area_id, is_active) on adult_trap to aedes_app;
-- Nothing is deleted: a wrong catch or release is voided with a reason.
grant update (voided_at, voided_by, void_reason) on adult_catch, male_release to aedes_app;
