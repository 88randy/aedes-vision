-- The board where the week is handed out: what changed, who was away, and how much fits in a day.

alter table organization
    add column daily_goal integer not null default 30 check (daily_goal between 1 and 500),
    -- From Sunday, which is 0.
    add column work_days smallint[] not null default '{1,2,3,4,5}'
        check (cardinality(work_days) between 1 and 7 and work_days <@ '{0,1,2,3,4,5,6}'::smallint[]);
grant update (daily_goal, work_days) on organization to aedes_app;

create type plan_change_kind as enum ('assigned', 'removed', 'moved', 'copied');

-- One action of a supervisor, however many points it touched.
create table plan_change (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    kind plan_change_kind not null,
    made_by uuid not null,
    made_at timestamptz not null default now(),
    undone_by uuid,
    undone_at timestamptz,
    unique (organization_id, id),
    check ((undone_by is null) = (undone_at is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, made_by) references membership (organization_id, id),
    foreign key (organization_id, undone_by) references membership (organization_id, id)
);
create index plan_change_by_center on plan_change (organization_id, center_id, made_at desc);

-- Moving a visit cancels it and makes another, so what was planned before is never lost.
alter table assignment
    add column change_id uuid,
    add column cancelled_by uuid,
    add column replaces uuid,
    add foreign key (organization_id, change_id) references plan_change (organization_id, id),
    add foreign key (organization_id, cancelled_by) references plan_change (organization_id, id),
    add foreign key (organization_id, replaces) references assignment (organization_id, id);
create index assignment_replaces on assignment (replaces) where replaces is not null;
create index assignment_change on assignment (change_id) where change_id is not null;
create index assignment_cancelled_by on assignment (cancelled_by) where cancelled_by is not null;
grant update (cancelled_by) on assignment to aedes_app;

alter table release_plan
    add column change_id uuid,
    add column cancelled_by uuid,
    add column replaces uuid,
    add foreign key (organization_id, change_id) references plan_change (organization_id, id),
    add foreign key (organization_id, cancelled_by) references plan_change (organization_id, id),
    add foreign key (organization_id, replaces) references release_plan (organization_id, id);
create index release_plan_replaces on release_plan (replaces) where replaces is not null;
create index release_plan_change on release_plan (change_id) where change_id is not null;
create index release_plan_cancelled_by on release_plan (cancelled_by) where cancelled_by is not null;
grant update (cancelled_by) on release_plan to aedes_app;

create type absence_kind as enum ('rest', 'vacation', 'sick', 'other');

create table absence (
    id uuid primary key,
    organization_id uuid not null references organization,
    membership_id uuid not null,
    kind absence_kind not null,
    from_on date not null,
    to_on date not null,
    created_by uuid not null,
    created_at timestamptz not null default now(),
    cancelled_at timestamptz,
    check (to_on between from_on and from_on + 366),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index absence_by_person on absence (membership_id, from_on) where cancelled_at is null;

alter table plan_change enable row level security, force row level security;
create policy tenant on plan_change using (organization_id = app_organization_id());
alter table absence enable row level security, force row level security;
create policy tenant on absence using (organization_id = app_organization_id());
grant select, insert on plan_change, absence to aedes_app;
grant update (undone_by, undone_at) on plan_change to aedes_app;
grant update (cancelled_at) on absence to aedes_app;

-- Visits and releases as one list, each with its quadrant.
create view planned with (security_invoker = true) as
    select false as is_release, a.id, a.organization_id, a.center_id, a.point_id, p.code as point_code, p.is_active,
           b.quadrant_id, b.code as block_code, a.membership_id, a.due_on, null::integer as quantity,
           exists (select 1 from visit v where v.assignment_id = a.id and v.voided_at is null) as is_done
    from assignment a
    join sampling_point p on p.id = a.point_id
    left join area b on b.id = p.block_id
    where a.cancelled_at is null
    union all
    select true, r.id, r.organization_id, r.center_id, r.point_id, p.code, p.is_active,
           p.quadrant_id, null, r.membership_id, r.due_on, r.quantity,
           exists (select 1 from release d where d.plan_id = r.id and d.voided_at is null)
    from release_plan r
    join release_point p on p.id = r.point_id
    where r.cancelled_at is null;

create view plannable with (security_invoker = true) as
    select false as is_release, p.id as point_id, p.organization_id, p.center_id, p.code as point_code,
           b.quadrant_id, b.code as block_code
    from sampling_point p left join area b on b.id = p.block_id where p.is_active
    union all
    select true, p.id, p.organization_id, p.center_id, p.code, p.quadrant_id, null
    from release_point p where p.is_active;
grant select on planned, plannable to aedes_app;

-- The visit that took the place of another, after any number of moves. The same one when it was not moved.
create function current_assignment(asked uuid) returns uuid language sql stable as $$
    with recursive chain as (
        select id, cancelled_at, 0 as step from assignment where id = asked
        union all
        select a.id, a.cancelled_at, c.step + 1 from assignment a join chain c on a.replaces = c.id where c.step < 1000
    )
    select id from chain order by cancelled_at is null desc, step limit 1
$$;

create function current_release_plan(asked uuid) returns uuid language sql stable as $$
    with recursive chain as (
        select id, cancelled_at, 0 as step from release_plan where id = asked
        union all
        select r.id, r.cancelled_at, c.step + 1 from release_plan r join chain c on r.replaces = c.id where c.step < 1000
    )
    select id from chain order by cancelled_at is null desc, step limit 1
$$;

-- What each change made or took away. What it moved is only in the first list, with where it was.
create view plan_change_line with (security_invoker = true) as
    select n.change_id, false as is_release, b.quadrant_id,
           o.membership_id as from_person, o.due_on as from_day, n.membership_id as to_person, n.due_on as to_day
    from assignment n
    join sampling_point p on p.id = n.point_id
    left join area b on b.id = p.block_id
    left join assignment o on o.id = n.replaces
    where n.change_id is not null
    union all
    select o.cancelled_by, false, b.quadrant_id, o.membership_id, o.due_on, null, null
    from assignment o
    join sampling_point p on p.id = o.point_id
    left join area b on b.id = p.block_id
    where o.cancelled_by is not null
      and not exists (select 1 from assignment n where n.replaces = o.id and n.change_id = o.cancelled_by)
    union all
    select n.change_id, true, p.quadrant_id, o.membership_id, o.due_on, n.membership_id, n.due_on
    from release_plan n
    join release_point p on p.id = n.point_id
    left join release_plan o on o.id = n.replaces
    where n.change_id is not null
    union all
    select o.cancelled_by, true, p.quadrant_id, o.membership_id, o.due_on, null, null
    from release_plan o
    join release_point p on p.id = o.point_id
    where o.cancelled_by is not null
      and not exists (select 1 from release_plan n where n.replaces = o.id and n.change_id = o.cancelled_by);
grant select on plan_change_line to aedes_app;
