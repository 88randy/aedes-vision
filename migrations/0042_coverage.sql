-- How much ground a programme actually covers: the people of an area, with the source of that number, and the
-- interval between rounds that the organization intends to keep.
--
-- The square kilometres are not stored again: every version of an area already holds its `area_m2`, computed
-- from its own shape.

alter table area
    add column households integer check (households between 0 and 100000000),
    -- Where the people and the households come from, and of which year. A number without them is not usable.
    add column people_source text check (length(trim(people_source)) between 1 and 200),
    add column people_year smallint check (people_year between 1900 and 2200),
    add constraint area_people_say_where check (
        (residents is null and households is null) or (people_source is not null and people_year is not null)
    );
grant update (households, people_source, people_year) on area to aedes_app;

-- The view gains the new columns at the end, where adding them is allowed.
create or replace view area_now with (security_invoker = true) as
    select a.id, a.organization_id, a.center_id, a.kind, a.quadrant_id, a.code,
           v.revision, v.is_active, v.shape, v.area_m2, v.perimeter_m,
           a.is_control, a.releases_start_on, a.residents,
           a.households, a.people_source, a.people_year
    from area a
    join lateral (select * from area_version v where v.area_id = a.id order by revision desc limit 1) v on true;

-- How often each organization means to come back to a release point. The app compares it with what happened; it
-- does not decide what the right interval is.
alter table organization
    add column release_every_days integer not null default 7 check (release_every_days between 1 and 365);
grant update (release_every_days) on organization to aedes_app;
