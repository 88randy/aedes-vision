-- How long the routes of field staff are kept.

alter table organization add column route_days int not null default 90 check (route_days between 1 and 3650);
grant update (route_days) on organization to aedes_app;

-- The daily cleaning runs without a person, one organization at a time, so it needs their ids and nothing else.
do $$
begin
    execute format('create policy maintenance on organization for select to %I using (true)', current_user);
end $$;

create function organization_ids() returns setof uuid
    language sql stable security definer set search_path = pg_catalog, public
    begin atomic
        select organization_id from organization;
    end;

create function forget_old_sessions() returns void
    language sql volatile security definer set search_path = pg_catalog, public
    begin atomic
        delete from session where expires_at < now() - interval '30 days';
    end;

revoke all on function organization_ids(), forget_old_sessions() from public;
grant execute on function organization_ids(), forget_old_sessions() to aedes_app;
