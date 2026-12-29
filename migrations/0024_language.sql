-- The first warehouse of a center is named in the language of its organization.
create or replace function add_first_warehouse() returns trigger language plpgsql as $$
begin
    insert into warehouse (organization_id, center_id, name)
    select new.organization_id, new.id, case language when 'en' then 'Main' else 'Principal' end
    from organization
    where organization.organization_id = new.organization_id;
    return new;
end;
$$;
