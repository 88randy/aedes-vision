-- Dengue in people, by week: the only outcome a Wolbachia programme is finally judged by.
-- Counts are always aggregated. Nothing about a patient is stored here.

create type dengue_source as enum ('national_open_data', 'health_authority');
-- What the source counted: a probable case, a confirmed one, or both together.
create type dengue_case_kind as enum ('probable', 'confirmed', 'probable_or_confirmed');

-- A quadrant can be part of the study: the one that receives releases, or the control that does not.
alter table area
    add column is_control boolean not null default false,
    add column releases_start_on date,
    add column residents integer check (residents between 1 and 100000000),
    add constraint area_study_is_for_quadrants
        check (kind = 'quadrant' or (not is_control and releases_start_on is null and residents is null)),
    add constraint area_control_releases_nothing check (not is_control or releases_start_on is null);
grant update (is_control, releases_start_on, residents) on area to aedes_app;
-- The view of the current shape of each area carries the study as well.
create or replace view area_now with (security_invoker = true) as
    select a.id, a.organization_id, a.center_id, a.kind, a.quadrant_id, a.code,
           v.revision, v.is_active, v.shape, v.area_m2, v.perimeter_m,
           a.is_control, a.releases_start_on, a.residents
    from area a
    join lateral (select * from area_version v where v.area_id = a.id order by revision desc limit 1) v on true;

-- Where the center is, as the national statistics name it: two digits of state and three of municipality.
alter table center add column municipality text check (municipality ~ '^[0-9]{5}$');
grant update (municipality) on center to aedes_app;

create table dengue_week (
    id uuid primary key,
    organization_id uuid not null references organization,
    -- A quadrant of this organization, or a municipality of the national data. One or the other, never both.
    area_id uuid,
    municipality text check (municipality ~ '^[0-9]{5}$'),
    week_start date not null,
    epi_year smallint not null check (epi_year between 1990 and 2200),
    epi_week smallint not null check (epi_week between 1 and 53),
    cases integer not null check (cases >= 0),
    -- Where the source splits them, and how many ended in a hospital or in a death.
    local_cases integer check (local_cases >= 0),
    imported_cases integer check (imported_cases >= 0),
    hospitalised integer check (hospitalised >= 0),
    deaths integer check (deaths >= 0),
    -- Insecticide applications that week, the cheaper signal of the same change.
    fogging integer check (fogging >= 0),
    -- The people behind the number, for cases per 100,000.
    residents integer check (residents between 1 and 100000000),
    source dengue_source not null,
    case_kind dengue_case_kind not null,
    -- The day the source was cut off, so a number never looks newer than it is.
    as_of date not null,
    note text check (length(trim(note)) between 1 and 500),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz,
    check ((area_id is null) <> (municipality is null)),
    check (coalesce(local_cases, 0) + coalesce(imported_cases, 0) <= cases),
    check (coalesce(hospitalised, 0) <= cases and coalesce(deaths, 0) <= cases),
    foreign key (organization_id, area_id) references area (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
-- One row per place and week. The keys are folded so that saving the same week again restates it.
create unique index dengue_week_place on dengue_week
    (organization_id, coalesce(area_id, '00000000-0000-0000-0000-000000000000'::uuid),
     coalesce(municipality, ''), week_start, case_kind);
alter table dengue_week enable row level security;
alter table dengue_week force row level security;
create policy tenant on dengue_week using (organization_id = (select app_organization_id()));
grant select, insert on dengue_week to aedes_app;
-- A week is corrected in place: a count of people is a fact that the source itself restates.
grant update (cases, local_cases, imported_cases, hospitalised, deaths, fogging, residents, as_of, note, updated_at)
    on dengue_week to aedes_app;
