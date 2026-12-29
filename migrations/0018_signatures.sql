-- Signatures drawn on a screen. A paper never changes after it is made, so what was signed is what is shown.

create type signed_paper as enum ('voucher', 'loan', 'return');
create type signature_side as enum ('gives', 'receives', 'records');

create table signature (
    id uuid primary key,
    organization_id uuid not null references organization,
    paper signed_paper not null,
    folio integer not null check (folio > 0),
    side signature_side not null,
    membership_id uuid not null,
    -- Lines inside a box of 600 by 300.
    drawing jsonb not null check (jsonb_typeof(drawing) = 'array' and length(drawing::text) <= 40000),
    signed_at timestamptz not null,
    received_at timestamptz not null default now(),
    -- The session or the phone where it was signed.
    captured_by uuid,
    device_id uuid,
    -- The first signature stays.
    unique (organization_id, paper, folio, side),
    check ((captured_by is null) <> (device_id is null)),
    foreign key (organization_id, membership_id) references membership (organization_id, id),
    foreign key (organization_id, captured_by) references membership (organization_id, id),
    foreign key (organization_id, device_id) references device (organization_id, id)
);
create index signature_by_person on signature (membership_id);

alter table signature enable row level security, force row level security;
create policy tenant on signature using (organization_id = app_organization_id());
grant select, insert on signature to aedes_app;

-- Everything that is signed: who made it, and who else has to sign.
create view paper with (security_invoker = true) as
    select 'voucher'::signed_paper as kind, m.folio, min(m.happened_at) as at, m.created_by as made_by,
           -- Missing when only the one who made it signs.
           (case when m.kind = 'reversal' then null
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
grant select on paper to aedes_app;

-- After a month nobody is asked anymore, though the paper can still be signed.
create view unsigned_paper with (security_invoker = true) as
    select p.* from paper p
    where p.is_open and p.awaited_side is not null and p.at > now() - interval '30 days'
      and not exists (select 1 from signature s
                      where s.organization_id = app_organization_id() and s.paper = p.kind and s.folio = p.folio
                        and s.side = p.awaited_side);
grant select on unsigned_paper to aedes_app;
