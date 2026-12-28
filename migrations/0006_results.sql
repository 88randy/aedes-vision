-- Results, visits that need attention, and history.

alter table organization
    add column max_distance_m integer not null default 100 check (max_distance_m between 10 and 5000),
    add column max_clock_min integer not null default 10 check (max_clock_min between 1 and 1440),
    add column max_bag_hours integer not null default 48 check (max_bag_hours between 1 and 720);
grant update (max_distance_m, max_clock_min, max_bag_hours) on organization to aedes_app;

alter table visit
    add column voided_by uuid,
    add column void_reason text check (length(trim(void_reason)) between 3 and 300),
    add foreign key (organization_id, voided_by) references membership (organization_id, id),
    add check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null));
grant update (voided_at, voided_by, void_reason) on visit to aedes_app;

create type problem_kind as enum ('far', 'clock', 'eggs', 'late');

-- Someone looked at the problem and the visit is fine.
create table accepted_problem (
    visit_id uuid not null,
    kind problem_kind not null,
    organization_id uuid not null references organization,
    accepted_by uuid not null,
    accepted_at timestamptz not null default now(),
    primary key (visit_id, kind),
    foreign key (organization_id, visit_id) references visit (organization_id, id),
    foreign key (organization_id, accepted_by) references membership (organization_id, id)
);
alter table accepted_problem enable row level security, force row level security;
create policy tenant on accepted_problem using (organization_id = app_organization_id());
grant select, insert on accepted_problem to aedes_app;

-- The name of a member.
create view person with (security_invoker = true) as
    select m.id, u.display_name as name from membership m join app_user u on u.id = m.user_id;
grant select on person to aedes_app;

-- The day where the organization works.
create function app_day(at timestamptz) returns date language sql stable
    return (at at time zone (select time_zone from organization where organization_id = app_organization_id()))::date;

create function distance_m(lat1 float8, lon1 float8, lat2 float8, lon2 float8) returns float8
    language sql immutable parallel safe
    return 12742000 * asin(least(1, sqrt(
        sin(radians(lat2 - lat1) / 2) ^ 2
        + cos(radians(lat1)) * cos(radians(lat2)) * sin(radians(lon2 - lon1) / 2) ^ 2)));

-- Problems are calculated, not stored, so correcting a record also clears its problem.
create view visit_problem with (security_invoker = true) as
    select v.id as visit_id, v.center_id, p.kind, p.amount
    from visit v
    join organization o on o.organization_id = v.organization_id
    join sampling_point s on s.id = v.point_id
    left join egg_count c on c.visit_id = v.id and c.voided_at is null
    left join bag_receipt r on r.visit_id = v.id
    cross join lateral (
        select 'far'::problem_kind as kind, distance_m(v.latitude, v.longitude, s.latitude, s.longitude) as amount
        -- The phone says how wrong its position can be.
        where distance_m(v.latitude, v.longitude, s.latitude, s.longitude) - coalesce(v.accuracy_m, 0) > o.max_distance_m
        union all
        select 'clock', v.clock_offset_s / 60.0 where abs(v.clock_offset_s::bigint) > o.max_clock_min * 60
        union all
        select 'eggs', c.eggs where v.has_eggs <> (c.eggs > 0)
        union all
        select 'late', extract(epoch from now() - v.device_time) / 3600
        where v.result = 'collected' and r.visit_id is null
          and v.device_time < now() - make_interval(hours => o.max_bag_hours)
    ) p
    where v.voided_at is null
      and not exists (select 1 from accepted_problem a where a.visit_id = v.id and a.kind = p.kind);
grant select on visit_problem to aedes_app;
