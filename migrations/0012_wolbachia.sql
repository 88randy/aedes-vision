-- Mosquitoes tested one by one to know how many carry Wolbachia.

create type pcr_stage as enum ('larva', 'adult');

create table pcr_sample (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    -- The quadrant is what the sample speaks about. It never changes, even if the point moves.
    quadrant_id uuid not null,
    code text not null check (code ~ '^W-[0-9]{6,}$'),
    -- The bag whose eggs were raised, when it came from an ovitrap.
    visit_id uuid,
    stage pcr_stage not null,
    collected_on date not null,
    quantity integer not null check (quantity between 1 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    unique (organization_id, id),
    unique (organization_id, code),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, quadrant_id) references area (organization_id, id),
    foreign key (organization_id, visit_id) references visit (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index pcr_sample_by_center on pcr_sample (organization_id, center_id, collected_on);

create table pcr_shipment (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    code text not null check (code ~ '^E-[0-9]{6,}$'),
    laboratory text not null check (length(trim(laboratory)) between 1 and 120),
    tracking text check (length(trim(tracking)) between 1 and 60),
    sent_on date not null,
    created_by uuid not null,
    created_at timestamptz not null default now(),
    unique (organization_id, id),
    unique (organization_id, code),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);

create table pcr_shipment_sample (
    shipment_id uuid not null,
    sample_id uuid not null,
    organization_id uuid not null references organization,
    primary key (shipment_id, sample_id),
    foreign key (organization_id, shipment_id) references pcr_shipment (organization_id, id),
    foreign key (organization_id, sample_id) references pcr_sample (organization_id, id)
);
create index pcr_shipment_by_sample on pcr_shipment_sample (sample_id);

-- Each try tests what the one before left invalid, so nothing is counted twice.
create table pcr_test (
    sample_id uuid not null,
    attempt integer not null check (attempt between 1 and 20),
    organization_id uuid not null references organization,
    positive integer not null check (positive >= 0),
    negative integer not null check (negative >= 0),
    invalid integer not null check (invalid >= 0),
    tested_on date not null,
    recorded_by uuid not null,
    recorded_at timestamptz not null default now(),
    primary key (sample_id, attempt),
    check (positive + negative + invalid > 0),
    foreign key (organization_id, sample_id) references pcr_sample (organization_id, id),
    foreign key (organization_id, recorded_by) references membership (organization_id, id)
);

alter table organization
    add column next_pcr_sample integer not null default 1,
    add column next_pcr_shipment integer not null default 1;
grant update (next_pcr_sample, next_pcr_shipment) on organization to aedes_app;

do $$
declare t text;
begin
    foreach t in array array['pcr_sample', 'pcr_shipment', 'pcr_shipment_sample', 'pcr_test'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on pcr_sample, pcr_shipment, pcr_shipment_sample, pcr_test to aedes_app;
grant update (voided_at, voided_by, void_reason) on pcr_sample to aedes_app;

-- What is known today about each sample that counts.
create view pcr_result with (security_invoker = true) as
    select s.id as sample_id, s.organization_id, s.center_id, s.quadrant_id, s.collected_on, s.quantity,
           coalesce(t.positive, 0)::integer as positive, coalesce(t.negative, 0)::integer as negative,
           s.quantity - coalesce(t.positive, 0)::integer - coalesce(t.negative, 0)::integer as pending,
           coalesce(t.attempts, 0)::integer as attempts
    from pcr_sample s
    left join lateral (
        select sum(positive) as positive, sum(negative) as negative, count(*) as attempts
        from pcr_test where sample_id = s.id
    ) t on true
    where s.voided_at is null;
grant select on pcr_result to aedes_app;
