-- Organizations of any country: their time, language, units and money, and centers with their own.

alter table organization
    add country text not null default 'MX' check (country ~ '^[A-Z]{2}$'),
    add language text not null default 'es' check (language in ('es', 'en')),
    add units text not null default 'metric' check (units in ('metric', 'imperial')),
    add currency text not null default 'MXN' check (currency ~ '^[A-Z]{3}$'),
    -- 0 is Sunday and 1 is Monday, the two starts that epidemiological calendars use.
    add week_start smallint not null default 0 check (week_start in (0, 1));
grant update (name, country, language, units, currency, week_start, time_zone) on organization to aedes_app;

-- Empty means the same as the organization.
alter table center
    add time_zone text,
    add daily_goal integer check (daily_goal between 1 and 500),
    add work_days smallint[] check (cardinality(work_days) between 1 and 7 and work_days <@ '{0,1,2,3,4,5,6}'),
    add home_latitude double precision check (home_latitude between -85 and 85),
    add home_longitude double precision check (home_longitude between -180 and 180),
    add home_zoom double precision check (home_zoom between 1 and 20),
    add check (num_nulls(home_latitude, home_longitude, home_zoom) in (0, 3));
grant update (time_zone, daily_goal, work_days, home_latitude, home_longitude, home_zoom) on center to aedes_app;

-- Which day it is, and when weeks start, in each center.
create view center_calendar with (security_invoker = true) as
    select c.id as center_id, c.organization_id, coalesce(c.time_zone, o.time_zone) as time_zone, o.week_start,
           coalesce(c.daily_goal, o.daily_goal) as daily_goal, coalesce(c.work_days, o.work_days) as work_days
    from center c join organization o on o.organization_id = c.organization_id;
grant select on center_calendar to aedes_app;

create function app_today(which uuid) returns date language sql stable
    return (select (now() at time zone time_zone)::date from center_calendar where center_id = which);

-- Small, and shown on every printed page, so it lives here and not with the photos.
create table organization_logo (
    organization_id uuid primary key references organization,
    png bytea not null check (octet_length(png) <= 524288),
    changed_at timestamptz not null default now()
);
alter table organization_logo enable row level security, force row level security;
create policy tenant on organization_logo using (organization_id = app_organization_id());
grant select, insert, delete on organization_logo to aedes_app;
grant update (png, changed_at) on organization_logo to aedes_app;

-- Who operates the server creates organizations. Their admins do not.
alter table app_user add can_create_organizations boolean not null default false;

create function create_organization(p_id uuid, p_name text, p_membership uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public as $$
begin
    if not exists (select 1 from app_user
                   where id = app_user_id() and is_active and can_create_organizations) then
        return false;
    end if;
    insert into organization (organization_id, name) values (p_id, p_name);
    insert into membership (id, organization_id, user_id, role) values (p_membership, p_id, app_user_id(), 'admin');
    return true;
end $$;
revoke all on function create_organization(uuid, text, uuid) from public;
grant execute on function create_organization(uuid, text, uuid) to aedes_app;

-- A tank costs hundreds of thousands in some currencies.
alter table fuel_load drop constraint fuel_load_cost_cents_check,
    add check (cost_cents between 0 and 1000000000);
alter table motorcycle_service drop constraint motorcycle_service_cost_cents_check,
    add check (cost_cents between 0 and 2000000000);
