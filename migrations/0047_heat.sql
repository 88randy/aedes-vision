-- What each organization calls a heat spell, and for how long afterwards a Wolbachia measurement is read with
-- that spell in mind. There is no published alert value, so the threshold ships empty: with none set, nothing is
-- flagged. The window has a default because it only decides how long a mark is shown, never what it means.
alter table organization
    add column heat_above_c real check (heat_above_c between 20 and 60),
    add column heat_weeks_after integer not null default 12 check (heat_weeks_after between 1 and 52);
grant update (heat_above_c, heat_weeks_after) on organization to aedes_app;

-- A spell that was seen in the weather of a center. It is kept, and not recomputed on the fly, so that the
-- supervisors are told once, and so that the reading that raised the alert stays on record.
create table heat_spell (
    id uuid primary key default gen_random_uuid(),
    organization_id uuid not null references organization,
    center_id uuid not null,
    started_on date not null,
    ended_on date not null check (ended_on >= started_on),
    -- The hottest reading of the spell, and the threshold that was in force when it was seen.
    highest real not null,
    above_c real not null,
    seen_at timestamptz not null default now(),
    unique (organization_id, center_id, started_on),
    foreign key (organization_id, center_id) references center (organization_id, id)
);
create index heat_spell_by_center on heat_spell (organization_id, center_id, started_on desc);

alter table heat_spell enable row level security, force row level security;
create policy tenant on heat_spell using (organization_id = (select app_organization_id()));
grant select, insert on heat_spell to aedes_app;
grant update (ended_on, highest) on heat_spell to aedes_app;

-- Supervisors of the center, and admins, hear about a spell: a measurement taken in the weeks that follow is
-- read with it in mind, and the programme may want to sample again.
create or replace function notices_of(p_membership uuid, p_since timestamptz)
    returns table (id uuid, at timestamptz, step text, code text, person text, body text, is_urgent boolean)
    language sql stable
    begin atomic
        with me as (select m.id, m.role from membership m where m.id = p_membership),
             near as (select i.* from incident i, me
                      where me.role = 'admin'
                         or me.role = 'supervisor' and exists (
                             select 1 from membership_center mc
                             where mc.membership_id = me.id and mc.center_id = i.center_id))
        select a.id, a.created_at, 'announced', null, null, a.body, false
        from announcement a, me where a.created_at > p_since
        union all
        select i.id, i.received_at, 'reported', i.code, p.name, i.description, i.is_urgent
        from near i join person p on p.id = i.reported_by, me
        where i.received_at > p_since and i.reported_by <> me.id and i.assignee_id is distinct from me.id
        union all
        select e.id, e.created_at, e.step::text, i.code, p.name, coalesce(e.note, i.description), i.is_urgent
        from incident_event e join near i on i.id = e.incident_id join person p on p.id = e.created_by, me
        where e.created_at > p_since and e.created_by <> me.id
          and (e.assignee_id = me.id
               or (e.step in ('commented', 'closed', 'reopened') and me.id in (i.reported_by, i.assignee_id)))
        union all
        select h.id, h.seen_at, 'heat', c.name, to_char(h.highest, 'FM999990.0'),
               to_char(h.started_on, 'YYYY-MM-DD') || '/' || to_char(h.ended_on, 'YYYY-MM-DD'), false
        from heat_spell h join center c on c.id = h.center_id, me
        where h.seen_at > p_since
          and (me.role = 'admin'
               or me.role = 'supervisor' and exists (
                   select 1 from membership_center mc
                   where mc.membership_id = me.id and mc.center_id = h.center_id));
    end;
