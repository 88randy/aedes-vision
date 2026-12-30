-- What the web tells each person, and what the development team writes to one organization or to everyone.

-- Notices are read from what already happened. Only until when each person looked is new.
alter table membership add notices_seen_at timestamptz not null default now();
grant update (notices_seen_at) on membership to aedes_app;

-- An announcement without organization is for everyone. Members read theirs, and only the functions write.
create table announcement (
    id uuid primary key,
    organization_id uuid references organization,
    body text not null check (length(trim(body)) between 3 and 1000),
    created_by uuid not null references app_user,
    created_at timestamptz not null default now(),
    voided_at timestamptz
);
create index announcement_by_date on announcement (created_at);

-- Who pressed that they read it on the phone. On the web, opening the notices is enough.
create table announcement_seen (
    announcement_id uuid not null references announcement,
    organization_id uuid not null references organization,
    membership_id uuid not null,
    seen_at timestamptz not null,
    primary key (announcement_id, membership_id),
    foreign key (organization_id, membership_id) references membership (organization_id, id)
);

alter table announcement enable row level security, force row level security;
alter table announcement_seen enable row level security, force row level security;
create policy tenant on announcement for select
    using (app_organization_id() is not null and voided_at is null
           and (organization_id is null or organization_id = app_organization_id()));
create policy tenant on announcement_seen using (organization_id = app_organization_id())
    with check (organization_id = app_organization_id());
create policy owner_writes on announcement using ((select app_is_owner())) with check ((select app_is_owner()));
create policy owner_reads on announcement_seen for select using ((select app_is_owner()));
grant select on announcement to aedes_app;
grant select, insert on announcement_seen to aedes_app;

-- How many people it is for and how many read it, never who.
create function developer_announcements()
    returns table (id uuid, client_name text, body text, sent_by text, created_at timestamptz, voided_at timestamptz,
                   people bigint, seen bigint)
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select a.id, o.name, a.body, u.display_name, a.created_at, a.voided_at, n.people, n.seen
        from announcement a
        join app_user u on u.id = a.created_by
        left join organization o on o.organization_id = a.organization_id
        cross join lateral (
            select count(distinct m.user_id) as people,
                   count(distinct m.user_id) filter (
                       where s.seen_at is not null or (m.role <> 'field' and m.notices_seen_at >= a.created_at)) as seen
            from membership m
            left join announcement_seen s on s.announcement_id = a.id and s.membership_id = m.id
            where m.is_active and m.created_at <= a.created_at
              and (a.organization_id is null or m.organization_id = a.organization_id)) n
        where is_developer(app_user_id())
        order by a.created_at desc, a.id desc;
    end;

create function announce(p_id uuid, p_organization uuid, p_body text) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    -- Sent again after losing the answer, it is the same one.
    insert into announcement (id, organization_id, body, created_by) values (p_id, p_organization, p_body, app_user_id())
    on conflict (id) do nothing;
    return true;
end $$;

create function withdraw_announcement(p_id uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    update announcement set voided_at = coalesce(voided_at, now()) where id = p_id;
    return found;
end $$;

revoke all on function developer_announcements(), announce(uuid, uuid, text), withdraw_announcement(uuid) from public;
grant execute on function developer_announcements(), announce(uuid, uuid, text), withdraw_announcement(uuid) to aedes_app;
