-- Reception and counting in the lab.

create table bag_receipt (
    visit_id uuid primary key,
    organization_id uuid not null references organization,
    received_by uuid not null,
    received_at timestamptz not null default now(),
    foreign key (organization_id, visit_id) references visit (organization_id, id),
    foreign key (organization_id, received_by) references membership (organization_id, id)
);

-- The image lives in object storage, under the organization and this identifier.
create table photo (
    id uuid primary key,
    organization_id uuid not null references organization,
    visit_id uuid not null,
    width integer not null check (width > 0),
    height integer not null check (height > 0),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    unique (organization_id, visit_id, id),
    foreign key (organization_id, visit_id) references visit (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index photo_by_visit on photo (visit_id, created_at);

create table egg_count (
    id uuid primary key,
    organization_id uuid not null references organization,
    visit_id uuid not null,
    photo_id uuid not null,
    -- Where each egg is, in pixels of the photo. The total cannot differ from the marks.
    mark_x integer[] not null check (array_position(mark_x, null) is null),
    mark_y integer[] not null check (array_position(mark_y, null) is null),
    eggs integer not null generated always as (cardinality(mark_x)) stored,
    counted_by uuid not null,
    counted_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    void_reason text check (length(trim(void_reason)) between 3 and 300),
    check (cardinality(mark_x) = cardinality(mark_y)),
    check ((voided_at is null) = (voided_by is null) and (voided_at is null) = (void_reason is null)),
    foreign key (organization_id, visit_id, photo_id) references photo (organization_id, visit_id, id),
    foreign key (organization_id, counted_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create unique index egg_count_valid on egg_count (visit_id) where voided_at is null;
create index egg_count_by_visit on egg_count (visit_id, counted_at);

do $$
declare t text;
begin
    foreach t in array array['bag_receipt', 'photo', 'egg_count'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on bag_receipt, photo, egg_count to aedes_app;
-- A bag received by mistake goes back, before anyone works on it.
grant delete on bag_receipt to aedes_app;
grant update (voided_at, voided_by, void_reason) on egg_count to aedes_app;
