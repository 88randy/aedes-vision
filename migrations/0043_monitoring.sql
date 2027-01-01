-- The quality of the monitoring network: which phase each quadrant is in, how often that phase means to read
-- its traps, and when two arms of a comparison are monitored so differently that comparing them misleads.

create type monitoring_phase as enum ('before', 'releasing', 'after', 'established');

-- Only a quadrant has a phase: a block is monitored as part of the quadrant that holds it.
alter table area
    add column phase monitoring_phase not null default 'before',
    add constraint area_phase_is_of_a_quadrant check (kind = 'quadrant' or phase = 'before');
grant update (phase) on area to aedes_app;

-- The view gains the new column at the end, where adding one is allowed.
create or replace view area_now with (security_invoker = true) as
    select a.id, a.organization_id, a.center_id, a.kind, a.quadrant_id, a.code,
           v.revision, v.is_active, v.shape, v.area_m2, v.perimeter_m,
           a.is_control, a.releases_start_on, a.residents,
           a.households, a.people_source, a.people_year, a.phase
    from area a
    join lateral (select * from area_version v where v.area_id = a.id order by revision desc limit 1) v on true;

-- How often each phase means to read its traps, and how far two densities may differ before the app says that
-- comparing them is not fair. The defaults follow what published programmes report; each organization changes
-- them. The app compares what happened with these numbers; it does not decide what they should be.
alter table organization
    add column read_before_days integer not null default 7 check (read_before_days between 1 and 365),
    add column read_releasing_days integer not null default 7 check (read_releasing_days between 1 and 365),
    add column read_after_days integer not null default 14 check (read_after_days between 1 and 365),
    add column read_established_days integer not null default 28 check (read_established_days between 1 and 365),
    add column density_gap_percent integer not null default 30 check (density_gap_percent between 1 and 100);
grant update (read_before_days, read_releasing_days, read_after_days, read_established_days, density_gap_percent)
    on organization to aedes_app;

-- A point is read when somebody visits it, whatever they found. The index serves "when was this last read".
create index visit_by_point_day on visit (organization_id, point_id, device_time) where voided_at is null;
