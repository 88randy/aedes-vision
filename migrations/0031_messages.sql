-- Messages from who plans to the phones of the field staff. Who receives each one is decided when it is sent.

create table message (
    id uuid primary key,
    organization_id uuid not null references organization,
    -- One person, everyone in a center, or everyone the author is in charge of when both are missing.
    person_id uuid,
    center_id uuid,
    body text not null check (length(trim(body)) between 3 and 1000),
    created_by uuid not null,
    created_at timestamptz not null default now(),
    voided_at timestamptz,
    voided_by uuid,
    check (num_nonnulls(person_id, center_id) <= 1),
    check ((voided_at is null) = (voided_by is null)),
    unique (organization_id, id),
    foreign key (organization_id, person_id) references membership (organization_id, id),
    foreign key (organization_id, center_id) references center (organization_id, id),
    foreign key (organization_id, created_by) references membership (organization_id, id),
    foreign key (organization_id, voided_by) references membership (organization_id, id)
);
create index message_by_date on message (organization_id, created_at desc, id desc);

create table message_recipient (
    message_id uuid not null,
    organization_id uuid not null,
    membership_id uuid not null,
    -- When a phone of the person downloaded it, and when the person said that they read it.
    received_at timestamptz,
    seen_at timestamptz,
    primary key (message_id, membership_id),
    foreign key (organization_id, message_id) references message (organization_id, id),
    foreign key (organization_id, membership_id) references membership (organization_id, id)
);
create index message_recipient_by_person on message_recipient (membership_id, message_id);

do $$
declare t text;
begin
    foreach t in array array['message', 'message_recipient'] loop
        execute format('alter table %I enable row level security', t);
        execute format('alter table %I force row level security', t);
        execute format('create policy tenant on %I using (organization_id = app_organization_id())
                        with check (organization_id = app_organization_id())', t);
    end loop;
end $$;
grant select, insert on message, message_recipient to aedes_app;
grant update (voided_at, voided_by) on message to aedes_app;
grant update (received_at, seen_at) on message_recipient to aedes_app;
