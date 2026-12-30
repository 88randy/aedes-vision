-- The notices that nobody saw on the web also go by email, unless the person does not want them.

alter table membership
    add wants_email boolean not null default true,
    add notices_emailed_at timestamptz not null default now();
grant update (wants_email, notices_emailed_at) on membership to aedes_app;

-- What one person should know, the same for the web and for the email. Nobody is told what they did themselves.
create function notices_of(p_membership uuid, p_since timestamptz)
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
               or (e.step in ('commented', 'closed', 'reopened') and me.id in (i.reported_by, i.assignee_id)));
    end;
revoke all on function notices_of(uuid, timestamptz) from public;
grant execute on function notices_of(uuid, timestamptz) to aedes_app;
