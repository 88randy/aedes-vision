-- The same facts as before, found by point, ovitrap, person or center instead of reading everything that ever happened.

drop index visit_trap;
create index visit_trap on visit (organization_id, trap_code, happened_at) where trap_code is not null;
-- Most visits say nothing about the ovitrap itself.
create index visit_trap_change on visit (point_id, happened_at)
    where voided_at is null and (trap_code is not null or result in ('damaged', 'lost', 'removed'));
create index trap_note_by_trap on trap_note (organization_id, trap_code, created_at) where trap_code is not null;
create index visit_by_person on visit (membership_id, happened_at);
create index release_by_person on release (membership_id, happened_at);
create index egg_count_by_person on egg_count (counted_by, counted_at);
create index incident_by_person on incident (reported_by, happened_at);
create index stock_movement_to_person on stock_movement (to_person_id) where to_person_id is not null;
create index stock_movement_from_person on stock_movement (from_person_id) where from_person_id is not null;
create index stock_movement_to_center on stock_movement (organization_id, to_center_id, happened_at);
create index stock_movement_from_center on stock_movement (organization_id, from_center_id, happened_at);

-- What visits and supervisors said about the ovitrap of a point.
create view trap_change with (security_invoker = true) as
    select id, organization_id, center_id, point_id, trap_code, happened_at,
           case when result in ('damaged', 'lost', 'removed') then result end as ended_by
    from visit
    where voided_at is null and (trap_code is not null or result in ('damaged', 'lost', 'removed'))
    union all
    select id, organization_id, center_id, point_id, trap_code, created_at, ended_by from trap_note;
grant select on trap_change to aedes_app;

create or replace view trap_stay with (security_invoker = true) as
    select c.id, c.organization_id, c.center_id, c.point_id, c.trap_code, c.happened_at as since,
           least(here.happened_at, elsewhere.happened_at) as until,
           case when here.id is null and elsewhere.id is null then null
                when here.id is null or elsewhere.happened_at < here.happened_at then 'moved'
                else coalesce(here.ended_by::text, 'replaced') end as ended_by
    from trap_change c
    left join lateral (
        select b.trap_code from trap_change b
        where b.point_id = c.point_id and (b.happened_at, b.id) < (c.happened_at, c.id)
        order by b.happened_at desc, b.id desc limit 1) before_here on true
    left join lateral (
        select b.point_id from trap_change b
        where b.organization_id = c.organization_id and b.trap_code = c.trap_code
          and (b.happened_at, b.id) < (c.happened_at, c.id)
        order by b.happened_at desc, b.id desc limit 1) before_trap on true
    left join lateral (
        select n.id, n.happened_at, n.ended_by from trap_change n
        where n.point_id = c.point_id and (n.happened_at, n.id) > (c.happened_at, c.id)
          and (n.ended_by is not null or n.trap_code <> c.trap_code)
        order by n.happened_at, n.id limit 1) here on true
    left join lateral (
        select n.id, n.happened_at from trap_change n
        where n.organization_id = c.organization_id and n.trap_code = c.trap_code and n.point_id <> c.point_id
          and (n.happened_at, n.id) > (c.happened_at, c.id)
        order by n.happened_at, n.id limit 1) elsewhere on true
    where c.trap_code is not null
      -- Reading the label of the one that was already there changes nothing.
      and (c.ended_by is not null or before_here.trap_code is distinct from c.trap_code
           or before_trap.point_id is distinct from c.point_id);

-- What puts a paddle at a point or takes it away.
create view paddle_change with (security_invoker = true) as
    select id, organization_id, center_id, point_id, membership_id, left_paddle, paddle_code, happened_at, result,
           id as visit_id
    from visit where voided_at is null and result <> 'closed'
    union all
    select id, organization_id, center_id, point_id, null, false, null, created_at, ended_by, null
    from trap_note where ended_by is not null;
grant select on paddle_change to aedes_app;

create or replace view paddle_stay with (security_invoker = true) as
    select c.id, c.organization_id, c.center_id, c.point_id, c.membership_id, c.paddle_code, c.happened_at as since,
           n.happened_at as until, n.result as ended_by, n.visit_id as ended_visit_id
    from paddle_change c
    left join lateral (
        select * from (
            (select v.id, v.happened_at, v.result, v.id as visit_id from visit v
             where v.point_id = c.point_id and (v.happened_at, v.id) > (c.happened_at, c.id)
               and v.voided_at is null and v.result <> 'closed'
             order by v.happened_at, v.id limit 1)
            union all
            (select t.id, t.created_at, t.ended_by, null from trap_note t
             where t.point_id = c.point_id and (t.created_at, t.id) > (c.happened_at, c.id) and t.ended_by is not null
             order by t.created_at, t.id limit 1)
        ) first order by happened_at, id limit 1) n on true
    where c.left_paddle;

-- The paddle that each visit found, for whoever starts from the visit.
create view paddle_found with (security_invoker = true) as
    select v.id as visit_id, b.paddle_code, b.happened_at as since, v.happened_at as until
    from visit v
    cross join lateral (
        select * from (
            (select o.id, o.left_paddle, o.paddle_code, o.happened_at from visit o
             where o.point_id = v.point_id and (o.happened_at, o.id) < (v.happened_at, v.id)
               and o.voided_at is null and o.result <> 'closed'
             order by o.happened_at desc, o.id desc limit 1)
            union all
            (select t.id, false, null, t.created_at from trap_note t
             where t.point_id = v.point_id and (t.created_at, t.id) < (v.happened_at, v.id) and t.ended_by is not null
             order by t.created_at desc, t.id desc limit 1)
        ) last order by happened_at desc, id desc limit 1) b
    where v.voided_at is null and v.result <> 'closed' and b.left_paddle;
grant select on paddle_found to aedes_app;

-- What is at each point now. Every phone asks for it each minute.
create view point_now with (security_invoker = true) as
    select p.id as point_id, case when moved.id is null then t.trap_code end as trap_code,
           case when d.left_paddle then d.paddle_code end as paddle_code,
           case when d.left_paddle then d.happened_at end as paddle_since
    from sampling_point p
    left join lateral (
        select * from trap_change c where c.point_id = p.id order by c.happened_at desc, c.id desc limit 1) t on true
    left join lateral (
        select n.id from trap_change n
        where n.organization_id = t.organization_id and n.trap_code = t.trap_code and n.point_id <> p.id
          and (n.happened_at, n.id) > (t.happened_at, t.id) limit 1) moved on true
    left join lateral (
        select * from (
            (select v.id, v.left_paddle, v.paddle_code, v.happened_at from visit v
             where v.point_id = p.id and v.voided_at is null and v.result <> 'closed'
             order by v.happened_at desc, v.id desc limit 1)
            union all
            (select n.id, false, null, n.created_at from trap_note n
             where n.point_id = p.id and n.ended_by is not null
             order by n.created_at desc, n.id desc limit 1)
        ) last order by happened_at desc, id desc limit 1) d on true;
grant select on point_now to aedes_app;

-- Vouchers are numbered in order, so the old ones are left out before adding anything up.
create or replace view unsigned_paper with (security_invoker = true) as
    select p.* from paper p
    where p.is_open and p.awaited_side is not null and p.at > now() - interval '30 days'
      and (p.kind <> 'voucher'
           or p.folio > coalesce((select m.folio from stock_movement m
                                  where m.organization_id = app_organization_id()
                                    and m.happened_at <= now() - interval '31 days'
                                  order by m.happened_at desc limit 1), 0))
      and not exists (select 1 from signature s
                      where s.organization_id = app_organization_id() and s.paper = p.kind and s.folio = p.folio
                        and s.side = p.awaited_side);

-- The day of each record is the one of the center where it happened.
create or replace view motorcycle_now with (security_invoker = true) as
    select m.id, coalesce(last.odometer, m.first_odometer) as odometer
    from motorcycle m
    join center_calendar o on o.center_id = m.center_id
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

-- The version before 0026 used it. It also made its creator an admin.
drop function create_organization(uuid, text, uuid);
