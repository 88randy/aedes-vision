-- Places inside a center where supplies are kept. Every center has at least one.

create table warehouse (
    id uuid primary key default gen_random_uuid(),
    organization_id uuid not null references organization,
    center_id uuid not null,
    name text not null check (length(trim(name)) between 1 and 120),
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, center_id, id),
    foreign key (organization_id, center_id) references center (organization_id, id)
);
create unique index warehouse_name on warehouse (center_id, lower(name));

-- The owner of the tables also obeys the policies, and here it has to see every organization.
alter table center no force row level security;
alter table stock_movement no force row level security;

insert into warehouse (organization_id, center_id, name) select organization_id, id, 'Principal' from center;

create function add_first_warehouse() returns trigger language plpgsql as $$
begin
    insert into warehouse (organization_id, center_id, name) values (new.organization_id, new.id, 'Principal');
    return null;
end $$;
create trigger first_warehouse after insert on center for each row execute function add_first_warehouse();

-- A holder is a shelf of a warehouse, or a person who carries goods of a center.
alter table stock_movement
    add column from_warehouse_id uuid,
    add column to_warehouse_id uuid;
update stock_movement m set from_warehouse_id = w.id
    from warehouse w where w.center_id = m.from_center_id and m.from_person_id is null;
update stock_movement m set to_warehouse_id = w.id
    from warehouse w where w.center_id = m.to_center_id and m.to_person_id is null;

do $$
declare c text;
begin
    -- It had no name. Goods can now move inside a center.
    select conname into strict c from pg_constraint
    where conrelid = 'stock_movement'::regclass and contype = 'c' and pg_get_constraintdef(oid) like '%IS DISTINCT FROM%';
    execute format('alter table stock_movement drop constraint %I', c);
end $$;
alter table stock_movement
    add check ((from_center_id, from_person_id, from_warehouse_id)
               is distinct from (to_center_id, to_person_id, to_warehouse_id)),
    add check (num_nonnulls(from_person_id, from_warehouse_id) = num_nonnulls(from_center_id)),
    add check (num_nonnulls(to_person_id, to_warehouse_id) = num_nonnulls(to_center_id)),
    add foreign key (organization_id, from_center_id, from_warehouse_id) references warehouse (organization_id, center_id, id),
    add foreign key (organization_id, to_center_id, to_warehouse_id) references warehouse (organization_id, center_id, id);

alter table center force row level security;
alter table stock_movement force row level security;
alter table warehouse enable row level security, force row level security;
create policy tenant on warehouse using (organization_id = app_organization_id());
grant select, insert on warehouse to aedes_app;
grant update (name, is_active) on warehouse to aedes_app;

-- What each holder has: a warehouse or a person.
drop view stock_now;
create view stock_now with (security_invoker = true) as
    select organization_id, lot_id, center_id, person_id, warehouse_id, sum(quantity)::bigint as quantity
    from (select organization_id, lot_id, to_center_id as center_id, to_person_id as person_id,
                 to_warehouse_id as warehouse_id, quantity
          from stock_movement where to_center_id is not null
          union all
          select organization_id, lot_id, from_center_id, from_person_id, from_warehouse_id, -quantity
          from stock_movement where from_center_id is not null) moved
    group by organization_id, lot_id, center_id, person_id, warehouse_id
    having sum(quantity) <> 0;
grant select on stock_now to aedes_app;

-- The name of a warehouse, only when its center has several. With one there is nothing to tell apart.
create function several_warehouse(p_id uuid) returns text language sql stable
    return (select w.name from warehouse w where w.id = p_id
            and exists (select 1 from warehouse o where o.center_id = w.center_id and o.id <> w.id));

-- Moving goods inside a center waits for nobody else to sign.
create or replace view paper with (security_invoker = true) as
    select 'voucher'::signed_paper as kind, m.folio, min(m.happened_at) as at, m.created_by as made_by,
           -- Missing when only the one who made it signs.
           (case when m.kind = 'reversal' then null
                 when m.kind = 'transfer' and m.from_center_id = m.to_center_id then null
                 when m.kind = 'transfer' or m.to_person_id is not null then 'receives'
                 when m.from_person_id is not null then 'gives' end)::signature_side as awaited_side,
           -- Missing in a transfer, which anyone in charge of the other center can sign.
           case when m.kind <> 'reversal' then coalesce(m.to_person_id, m.from_person_id) end as awaited_id,
           -- Where the other one is.
           coalesce(m.to_center_id, m.from_center_id) as center_id,
           coalesce(m.from_center_id, m.to_center_id) as origin_id,
           -- What was undone is not waited for.
           bool_or(m.kind <> 'reversal' and not exists (select 1 from stock_movement r where r.reverses_id = m.id))
               as is_open
    from stock_movement m
    group by m.folio, m.created_by, 5, 6, 7, 8
    union all
    select 'loan', l.folio, l.given_at, l.given_by, 'receives', l.membership_id, b.center_id, b.center_id,
           l.returned_at is null
    from motorcycle_loan l join motorcycle b on b.id = l.motorcycle_id
    union all
    select 'return', l.folio, l.returned_at, l.returned_by, 'gives', l.membership_id, b.center_id, b.center_id, true
    from motorcycle_loan l join motorcycle b on b.id = l.motorcycle_id
    where l.returned_at is not null;
