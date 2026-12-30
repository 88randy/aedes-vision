-- A shipment to the laboratory can be followed: received there, answered, or voided. And one result can be undone.

alter table pcr_shipment
    add column received_on date,
    add column received_by uuid,
    add column received_at timestamptz,
    add column voided_at timestamptz,
    add column voided_by uuid,
    add column void_reason text check (length(trim(void_reason)) between 3 and 300),
    add check ((received_on is null) = (received_by is null) and (received_on is null) = (received_at is null)),
    add check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    add foreign key (organization_id, received_by) references membership (organization_id, id),
    add foreign key (organization_id, voided_by) references membership (organization_id, id);
grant update (received_on, received_by, received_at, voided_at, voided_by, void_reason) on pcr_shipment to aedes_app;
create index pcr_shipment_by_center on pcr_shipment (organization_id, center_id, created_at desc);

-- Which shipment a result answers. Without one, it was tested here.
alter table pcr_test
    add column shipment_id uuid,
    add column voided_at timestamptz,
    add column voided_by uuid,
    add column void_reason text check (length(trim(void_reason)) between 3 and 300),
    add check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    add foreign key (organization_id, voided_by) references membership (organization_id, id);

-- Until now the first result after a shipment answered it.
alter table pcr_test no force row level security;
alter table pcr_shipment no force row level security;
alter table pcr_shipment_sample no force row level security;
update pcr_test t set shipment_id = (
    select e.id from pcr_shipment_sample es join pcr_shipment e on e.id = es.shipment_id
    where es.sample_id = t.sample_id and e.created_at <= t.recorded_at
      and not exists (select 1 from pcr_test b
                      where b.sample_id = t.sample_id and b.attempt < t.attempt and b.recorded_at >= e.created_at)
    order by e.created_at desc limit 1);
alter table pcr_test force row level security;
alter table pcr_shipment force row level security;
alter table pcr_shipment_sample force row level security;

alter table pcr_test
    add foreign key (shipment_id, sample_id) references pcr_shipment_sample (shipment_id, sample_id);
create index pcr_test_by_shipment on pcr_test (shipment_id) where shipment_id is not null;
grant update (voided_at, voided_by, void_reason) on pcr_test to aedes_app;

create or replace view pcr_result with (security_invoker = true) as
    select s.id as sample_id, s.organization_id, s.center_id, s.quadrant_id, s.collected_on, s.quantity,
           coalesce(t.positive, 0)::integer as positive, coalesce(t.negative, 0)::integer as negative,
           s.quantity - coalesce(t.positive, 0)::integer - coalesce(t.negative, 0)::integer as pending,
           coalesce(t.attempts, 0)::integer as attempts
    from pcr_sample s
    left join lateral (
        select sum(positive) as positive, sum(negative) as negative, count(*) as attempts
        from pcr_test where sample_id = s.id and voided_at is null
    ) t on true
    where s.voided_at is null;

-- The samples that a laboratory has not answered. Each one is in one shipment at most.
create view pcr_away with (security_invoker = true) as
    select es.sample_id, es.organization_id, e.id as shipment_id, e.code
    from pcr_shipment_sample es
    join pcr_shipment e on e.id = es.shipment_id
    join pcr_sample s on s.id = es.sample_id
    where e.voided_at is null and s.voided_at is null
      and not exists (select 1 from pcr_test t
                      where t.sample_id = es.sample_id and t.shipment_id = e.id and t.voided_at is null);
grant select on pcr_away to aedes_app;

-- The receipt of the courier, or the answer that the laboratory signed.
create table pcr_file (
    id uuid primary key,
    organization_id uuid not null references organization,
    shipment_id uuid not null,
    name text not null check (length(trim(name)) between 1 and 120),
    is_pdf boolean not null,
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    check ((voided_at is null) = (voided_by is null)),
    foreign key (organization_id, shipment_id) references pcr_shipment (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index pcr_file_by_shipment on pcr_file (shipment_id);
alter table pcr_file enable row level security;
alter table pcr_file force row level security;
create policy tenant on pcr_file using (organization_id = app_organization_id());
grant select, insert on pcr_file to aedes_app;
grant update (voided_at, voided_by) on pcr_file to aedes_app;

create index pcr_sample_newest on pcr_sample (organization_id, center_id, created_at desc, id desc);
create index pcr_sample_by_quadrant on pcr_sample (quadrant_id, collected_on);
