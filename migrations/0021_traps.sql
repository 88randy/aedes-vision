-- Which ovitrap is at each point, which paddle it holds, and what each visit used.

alter table organization
    add column next_trap integer not null default 1,
    add column next_paddle integer not null default 1;
grant update (next_trap, next_paddle) on organization to aedes_app;

alter table visit
    -- The ovitrap that this visit left at the point, when it was not already there.
    add column trap_code text check (trap_code ~ '^[A-Z0-9-]{1,20}$'),
    -- Missing when the phone could not say it.
    add column left_paddle boolean,
    -- Labels are optional: a paddle without one is still followed by its point.
    add column paddle_code text check (paddle_code ~ '^[A-Z0-9-]{1,20}$'),
    add check (paddle_code is null or left_paddle),
    add check (result not in ('closed', 'removed') or (trap_code is null and left_paddle is not true)),
    add check (result <> 'installed' or trap_code is not null);
-- A label is for one paddle, so its code finds one visit.
create unique index visit_paddle on visit (organization_id, paddle_code) where voided_at is null;
create index visit_trap on visit (organization_id, trap_code) where trap_code is not null;

-- The same facts, written by a supervisor instead of a visit.
create table trap_note (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    point_id uuid not null,
    -- The one that is there now, or why there is none.
    trap_code text check (trap_code ~ '^[A-Z0-9-]{1,20}$'),
    ended_by visit_result check (ended_by in ('damaged', 'lost', 'removed')),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    check ((trap_code is null) <> (ended_by is null)),
    foreign key (organization_id, center_id, point_id) references sampling_point (organization_id, center_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index trap_note_by_point on trap_note (point_id, created_at);

-- What a visit used, of what the person carried. Closing the day takes it from their name.
create table visit_supply (
    visit_id uuid not null,
    lot_id uuid not null,
    organization_id uuid not null references organization,
    quantity integer not null check (quantity between 1 and 100000),
    -- The closing that already counted it.
    operation_id uuid,
    primary key (visit_id, lot_id),
    foreign key (organization_id, visit_id) references visit (organization_id, id),
    foreign key (organization_id, lot_id) references supply_lot (organization_id, id)
);
create index visit_supply_open on visit_supply (organization_id, lot_id) where operation_id is null;

do $$
declare t text;
begin
    foreach t in array array['trap_note', 'visit_supply'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;
grant select, insert on trap_note, visit_supply to aedes_app;
grant update (operation_id) on visit_supply to aedes_app;

-- Where each ovitrap has been. Calculated, so a visit that arrives late or is voided puts everything in its place.
create view trap_stay with (security_invoker = true) as
    with change as (
        select id, organization_id, center_id, point_id, trap_code, happened_at,
               case when result in ('damaged', 'lost', 'removed') then result end as ended_by
        from visit
        where voided_at is null and (trap_code is not null or result in ('damaged', 'lost', 'removed'))
        union all
        select id, organization_id, center_id, point_id, trap_code, created_at, ended_by from trap_note
    ), ordered as (
        select *, lag(trap_code) over here as before_here, lag(point_id) over trap as before_point
        from change
        window here as (partition by point_id order by happened_at, id),
               trap as (partition by organization_id, trap_code order by happened_at, id)
    ), started as (
        select *, lead(happened_at) over here as next_here, lead(ended_by) over here as next_reason,
               lead(happened_at) over trap as next_elsewhere
        from ordered
        -- Reading the label of the one that was already there changes nothing.
        where trap_code is null or ended_by is not null
           or (trap_code, point_id) is distinct from (before_here, before_point)
        window here as (partition by point_id order by happened_at, id),
               trap as (partition by organization_id, trap_code order by happened_at, id)
    )
    select id, organization_id, center_id, point_id, trap_code, happened_at as since,
           least(next_here, next_elsewhere) as until,
           case when next_here is null and next_elsewhere is null then null
                when next_here is null or next_elsewhere < next_here then 'moved'
                else coalesce(next_reason::text, 'replaced') end as ended_by
    from started where trap_code is not null;
grant select on trap_stay to aedes_app;

-- Every paddle left at a point, until the next visit that found the ovitrap, or did not find it.
create view paddle_stay with (security_invoker = true) as
    select id, organization_id, center_id, point_id, membership_id, paddle_code, happened_at as since,
           until, ended_by, ended_visit_id
    from (
        select *, lead(happened_at) over here as until, lead(result) over here as ended_by,
               lead(visit_id) over here as ended_visit_id
        from (
            select id, organization_id, center_id, point_id, membership_id, left_paddle, paddle_code, happened_at,
                   result, id as visit_id
            from visit where voided_at is null and result <> 'closed'
            union all
            select id, organization_id, center_id, point_id, null, false, null, created_at, ended_by, null
            from trap_note where ended_by is not null
        ) change
        window here as (partition by point_id order by happened_at, id)
    ) stay
    where left_paddle;
grant select on paddle_stay to aedes_app;

-- What the visits of each person used and no closing has counted yet.
create view reported_use with (security_invoker = true) as
    select v.organization_id, v.membership_id as person_id, v.center_id, u.lot_id, sum(u.quantity)::bigint as quantity
    from visit_supply u join visit v on v.id = u.visit_id
    where u.operation_id is null and v.voided_at is null
    group by v.organization_id, v.membership_id, v.center_id, u.lot_id;
grant select on reported_use to aedes_app;
