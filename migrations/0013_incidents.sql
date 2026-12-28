-- Something went wrong in the field, and what was done about it.

create type incident_kind as enum
    ('ovitrap', 'community', 'safety', 'accident', 'motorcycle', 'phone', 'supplies', 'other');
create type incident_step as enum ('assigned', 'commented', 'raised', 'lowered', 'closed', 'reopened');

create table incident (
    id uuid primary key,
    organization_id uuid not null references organization,
    center_id uuid not null,
    code text not null check (code ~ '^I-[0-9]{6,}$'),
    kind incident_kind not null,
    description text not null check (length(trim(description)) between 3 and 1000),
    latitude double precision check (latitude between -90 and 90),
    longitude double precision check (longitude between -180 and 180),
    accuracy_m real check (accuracy_m >= 0),
    happened_at timestamptz not null,
    reported_by uuid not null,
    -- Missing when it was reported on the web.
    device_id uuid,
    received_at timestamptz not null default now(),
    -- How it is today. Each change is also a row of incident_event.
    is_urgent boolean not null,
    assignee_id uuid,
    closed_at timestamptz,
    unique (organization_id, id),
    unique (organization_id, code),
    check ((latitude is null) = (longitude is null)),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, reported_by) references membership (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id),
    foreign key (organization_id, assignee_id) references membership (organization_id, id)
);
create index incident_by_center on incident (organization_id, center_id, happened_at);

create table incident_event (
    id uuid primary key,
    organization_id uuid not null references organization,
    incident_id uuid not null,
    step incident_step not null,
    -- The comment, or the reason to close or reopen.
    note text check (length(trim(note)) between 3 and 1000),
    assignee_id uuid,
    created_by uuid not null,
    created_at timestamptz not null default now(),
    check ((step = 'assigned') = (assignee_id is not null)),
    check ((step in ('commented', 'closed', 'reopened')) = (note is not null)),
    foreign key (organization_id, incident_id) references incident (organization_id, id),
    foreign key (organization_id, assignee_id) references membership (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id)
);
create index incident_event_by_incident on incident_event (incident_id, created_at);

alter table organization add column next_incident integer not null default 1;
grant update (next_incident) on organization to aedes_app;

do $$
declare t text;
begin
    foreach t in array array['incident', 'incident_event'] loop
        execute format('alter table %I enable row level security, force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())', t);
    end loop;
end $$;

grant select, insert on incident, incident_event to aedes_app;
grant update (is_urgent, assignee_id, closed_at) on incident to aedes_app;
