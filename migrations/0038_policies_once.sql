-- The organization is read once for each query and not once for each row, which took most of the time of some lists.
-- It needs every table for an instant. If one is busy, the deployment fails and can be repeated.
set local lock_timeout = '5s';

do $$
declare
    one record;
begin
    for one in select tablename, policyname from pg_policies
               where schemaname = 'public' and qual = '(organization_id = app_organization_id())'
    loop
        execute format('alter policy %I on %I using (organization_id = (select app_organization_id()))',
                       one.policyname, one.tablename);
    end loop;
end $$;
