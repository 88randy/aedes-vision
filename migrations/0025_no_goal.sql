-- How many points each person gets is up to who plans the week, so there is no goal to compare with.

-- The function lets go of the view while it changes.
create or replace function app_today(which uuid) returns date language sql stable return current_date;
drop view center_calendar;
create view center_calendar with (security_invoker = true) as
    select c.id as center_id, c.organization_id, coalesce(c.time_zone, o.time_zone) as time_zone, o.week_start,
           coalesce(c.work_days, o.work_days) as work_days
    from center c join organization o on o.organization_id = c.organization_id;
grant select on center_calendar to aedes_app;
create or replace function app_today(which uuid) returns date language sql stable
    return (select (now() at time zone time_zone)::date from center_calendar where center_id = which);

alter table organization drop column daily_goal;
alter table center drop column daily_goal;
