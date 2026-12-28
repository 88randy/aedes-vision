-- Supplies: what there is, where, who carries it, and everything that happened to it.

create type supply_unit as enum ('piece', 'box', 'package', 'liter', 'milliliter', 'kilogram', 'gram');

create table supply (
    id uuid primary key,
    organization_id uuid not null references organization,
    name text not null check (length(trim(name)) between 1 and 120),
    unit supply_unit not null,
    -- Each center is warned below this quantity.
    min_stock integer check (min_stock between 1 and 1000000),
    expires boolean not null,
    is_active boolean not null default true,
    created_at timestamptz not null default now(),
    unique (organization_id, id)
);
create unique index supply_name on supply (organization_id, lower(name));

-- What arrived together. Its code is printed as a QR on every box.
create table supply_lot (
    id uuid primary key,
    organization_id uuid not null references organization,
    supply_id uuid not null,
    code text not null check (code ~ '^L-[0-9]{6,}$'),
    maker_code text check (length(trim(maker_code)) between 1 and 40),
    expires_on date,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code),
    foreign key (organization_id, supply_id) references supply (organization_id, id)
);
create index supply_lot_by_supply on supply_lot (supply_id);

alter table organization
    add column next_lot integer not null default 1,
    add column next_folio integer not null default 1;
grant update (next_lot, next_folio) on organization to aedes_app;

create type movement_kind as enum
    ('entry', 'transfer', 'hand_out', 'give_back', 'use', 'loss', 'count', 'reversal');

-- Goods go from one holder to another. A holder is a center, or a person who carries goods of a center.
-- Nobody is the outside: where entries come from, and where what was used or lost goes.
-- Quantities are never stored apart: they are the sum of this table.
create table stock_movement (
    id uuid primary key,
    organization_id uuid not null references organization,
    -- What was sent together. Sending it twice changes nothing.
    operation_id uuid not null,
    -- The number of the operation that people read and print.
    folio integer not null check (folio > 0),
    kind movement_kind not null,
    lot_id uuid not null,
    quantity integer not null check (quantity > 0),
    from_center_id uuid,
    from_person_id uuid,
    to_center_id uuid,
    to_person_id uuid,
    reason text check (length(trim(reason)) between 3 and 300),
    reverses_id uuid unique,
    created_by uuid not null,
    -- Not the start of the transaction, because operations wait for their turn.
    happened_at timestamptz not null default clock_timestamp(),
    unique (organization_id, id),
    check (from_center_id is not null or to_center_id is not null),
    check (from_person_id is null or from_center_id is not null),
    check (to_person_id is null or to_center_id is not null),
    check ((from_center_id, from_person_id) is distinct from (to_center_id, to_person_id)),
    check ((kind = 'reversal') = (reverses_id is not null)),
    check (kind not in ('loss', 'count', 'reversal') or reason is not null),
    foreign key (organization_id, lot_id) references supply_lot (organization_id, id),
    foreign key (organization_id, from_center_id) references center (organization_id, id),
    foreign key (organization_id, to_center_id) references center (organization_id, id),
    foreign key (organization_id, from_person_id) references membership (organization_id, id),
    foreign key (organization_id, to_person_id) references membership (organization_id, id),
    foreign key (organization_id, reverses_id) references stock_movement (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index stock_movement_by_lot on stock_movement (lot_id);
create index stock_movement_by_time on stock_movement (organization_id, happened_at);
create index stock_movement_by_operation on stock_movement (organization_id, operation_id);
create index stock_movement_by_folio on stock_movement (organization_id, folio);

alter table supply enable row level security, force row level security;
create policy tenant on supply using (organization_id = app_organization_id());
alter table supply_lot enable row level security, force row level security;
create policy tenant on supply_lot using (organization_id = app_organization_id());
alter table stock_movement enable row level security, force row level security;
create policy tenant on stock_movement using (organization_id = app_organization_id());

grant select, insert on supply, supply_lot, stock_movement to aedes_app;
grant update (name, min_stock, is_active) on supply to aedes_app;

-- What each holder has. Without a person, it is in the center.
create view stock_now with (security_invoker = true) as
    select organization_id, lot_id, center_id, person_id, sum(quantity)::bigint as quantity
    from (select organization_id, lot_id, to_center_id as center_id, to_person_id as person_id, quantity
          from stock_movement where to_center_id is not null
          union all
          select organization_id, lot_id, from_center_id, from_person_id, -quantity
          from stock_movement where from_center_id is not null) moved
    group by organization_id, lot_id, center_id, person_id
    having sum(quantity) <> 0;
grant select on stock_now to aedes_app;
