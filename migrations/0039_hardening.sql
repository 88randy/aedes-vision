-- The server creates accounts, but nobody enters the development team without the functions made for that.
revoke insert on app_user from aedes_app;
grant insert (id, email, display_name) on app_user to aedes_app;

-- Without pg_temp at the end, a temporary table with the name of a real one is found first.
do $$
declare
    one regprocedure;
begin
    for one in select oid::regprocedure from pg_proc
               where prosecdef and pronamespace = 'public'::regnamespace
    loop
        execute format('alter function %s set search_path = pg_catalog, public, pg_temp', one);
    end loop;
end $$;

-- What the development team announces to one organization is in the list of who did what of that organization.
create policy owner_writes on audit_event for insert with check ((select app_is_owner()));

create or replace function announce(p_id uuid, p_organization uuid, p_body text) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public, pg_temp as $$
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    -- Sent again after losing the answer, it is the same one.
    insert into announcement (id, organization_id, body, created_by) values (p_id, p_organization, p_body, app_user_id())
    on conflict (id) do nothing;
    if found and p_organization is not null then
        insert into audit_event (id, organization_id, actor_id, action)
        values (gen_random_uuid(), p_organization, app_user_id(), 'message_sent');
    end if;
    return true;
end $$;

create or replace function withdraw_announcement(p_id uuid) returns boolean
    language plpgsql volatile security definer set search_path = pg_catalog, public, pg_temp as $$
declare
    organization uuid;
begin
    if not is_developer(app_user_id()) then
        return false;
    end if;
    update announcement set voided_at = now() where id = p_id and voided_at is null
    returning organization_id into organization;
    if organization is not null then
        insert into audit_event (id, organization_id, actor_id, action)
        values (gen_random_uuid(), organization, app_user_id(), 'message_voided');
    end if;
    return exists (select 1 from announcement where id = p_id);
end $$;
