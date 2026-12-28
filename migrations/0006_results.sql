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

-- What the phone could not know, decided once when the visit arrives. Moving a point later changes nothing.
alter table visit
    -- When it happened, without the error of the phone clock.
    add column happened_at timestamptz not null,
    add column distance_m double precision;

create function distance_m(lat1 float8, lon1 float8, lat2 float8, lon2 float8) returns float8
    language sql immutable strict parallel safe
    return 12742000 * asin(least(1, sqrt(
        sin(radians(lat2 - lat1) / 2) ^ 2
        + cos(radians(lat1)) * cos(radians(lat2)) * sin(radians(lon2 - lon1) / 2) ^ 2)));

create function visit_arrives() returns trigger language plpgsql as $$
begin
    new.happened_at := new.device_time - make_interval(secs => new.clock_offset_s);
    new.distance_m := (select distance_m(new.latitude, new.longitude, p.latitude, p.longitude)
                       from sampling_point p where p.id = new.point_id);
    return new;
end $$;
create trigger visit_arrives before insert on visit for each row execute function visit_arrives();

drop index visit_by_center;
create index visit_by_center on visit (organization_id, center_id, happened_at);
drop index visit_by_point;
create index visit_by_point on visit (point_id, happened_at);
-- Voided visits too, for the history.
create index visit_by_bag on visit (organization_id, bag_code);
create index visit_by_workday on visit (workday_id);

create type problem_kind as enum ('far', 'nowhere', 'clock', 'eggs', 'late');

-- Someone looked at the problem and the visit is fine.
create table accepted_problem (
    visit_id uuid not null,
    kind problem_kind not null,
    -- What was accepted. Another number of eggs is another problem.
    amount double precision not null,
    organization_id uuid not null references organization,
    accepted_by uuid not null,
    accepted_at timestamptz not null default now(),
    primary key (visit_id, kind, amount),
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

-- Problems are calculated, not stored, so correcting a record also clears its problem.
-- Two months are enough to react, and keep the list short when a limit changes.
create view visit_problem with (security_invoker = true) as
    select v.id as visit_id, v.center_id, v.happened_at, p.kind, p.amount::float8 as amount
    from visit v
    join organization o on o.organization_id = v.organization_id
    left join egg_count c on c.visit_id = v.id and c.voided_at is null
    left join bag_receipt r on r.visit_id = v.id
    cross join lateral (
        -- The phone says how wrong its position can be.
        select 'far'::problem_kind as kind, v.distance_m as amount
        where v.distance_m - coalesce(v.accuracy_m, 0) > o.max_distance_m
        union all
        -- Without a position, or with one too vague to prove anything.
        select 'nowhere', coalesce(v.accuracy_m, 0)
        where v.distance_m is null
           or (v.accuracy_m > o.max_distance_m and v.distance_m - v.accuracy_m <= o.max_distance_m)
        union all
        select 'clock', v.clock_offset_s / 60.0 where abs(v.clock_offset_s::bigint) > o.max_clock_min * 60
        union all
        select 'eggs', c.eggs where v.has_eggs <> (c.eggs > 0)
        union all
        select 'late', extract(epoch from now() - v.happened_at) / 3600
        where v.result = 'collected' and r.visit_id is null
          and v.happened_at < now() - make_interval(hours => o.max_bag_hours)
    ) p
    where v.voided_at is null and v.happened_at > now() - interval '60 days'
      and not exists (select 1 from accepted_problem a
                      where a.visit_id = v.id and a.kind = p.kind and (p.kind <> 'eggs' or a.amount = p.amount));
grant select on visit_problem to aedes_app;
