-- Ten weeks of invented work in two centers, to try the application out. Nothing here is real.
-- Runs as the owner, with app.organization_id set, after demo.rs wrote demo.admin and demo.password_hash.

create temporary table demo_person (name text, role member_role, email text, center integer, turn integer, id uuid,
    user_id uuid, device_id uuid) on commit drop;
insert into demo_person values
    ('Carla Ríos', 'supervisor', 'carla', null, null), ('Omar Vega', 'lab', 'omar', null, null),
    ('Luz Mora', 'field', 'luz', 1, 0), ('Iván Cruz', 'field', 'ivan', 1, 1), ('Sofía León', 'field', 'sofia', 1, 2),
    ('Mateo Gil', 'field', 'mateo', 2, 0), ('Elena Paz', 'field', 'elena', 2, 1);
update demo_person set id = gen_random_uuid(), user_id = gen_random_uuid(),
    device_id = case role when 'field' then gen_random_uuid() end;

create temporary table demo_center (n integer, id uuid, code text, name text, latitude float, longitude float) on commit drop;
insert into demo_center values
    (1, gen_random_uuid(), 'DEMO-1', 'Centro Demo Norte', 19.4130, -99.1760),
    (2, gen_random_uuid(), 'DEMO-2', 'Centro Demo Sur', 19.3800, -99.1720);

do $$
#variable_conflict use_column
declare
    org uuid := app_organization_id();
    admin uuid := current_setting('demo.admin')::uuid;
    zone text; today date; base date; tomorrow date; bag integer; trap integer; paddle integer; lot integer;
    folio integer; capsules integer; sample integer; shipment integer; incident_n integer; loan integer;
    boss uuid; lab uuid; at timestamptz; c record; p record; r record; s record; v_id uuid; a_id uuid; b_id uuid;
    -- Working days from today for each of the six quadrants of a center.
    turns integer[] := '{0,-1,0,1,2,-2}';
    names text[] := '{Roble,Encino,Fresno,Cedro,Olmo,Sauce,Pino,Laurel}';
    drawing jsonb;
begin
    perform setseed(0.42);
    select time_zone, next_bag, next_trap, next_paddle, next_lot, next_folio, next_capsule_lot, next_pcr_sample,
           next_pcr_shipment, next_incident, next_loan
        into zone, bag, trap, paddle, lot, folio, capsules, sample, shipment, incident_n, loan
        from organization where organization_id = org for update;
    today := (now() at time zone zone)::date;
    -- On weekends, as if it were Friday.
    base := today - greatest(extract(isodow from today)::integer - 5, 0);
    select jsonb_build_array(jsonb_agg(jsonb_build_array(80 + i * 11, 150 + round(60 * sin(i * 0.75) * (1 - i / 55.0)))
        order by i)) into drawing from generate_series(0, 40) i;

    -- People
    insert into app_user (id, email, display_name) select user_id, email || '@example.test', name from demo_person;
    insert into user_credential (user_id, password_hash)
        select user_id, current_setting('demo.password_hash') from demo_person where role <> 'field';
    insert into membership (id, organization_id, user_id, role) select id, org, user_id, role from demo_person;
    insert into center (id, organization_id, code, name, home_latitude, home_longitude, home_zoom)
        select id, org, code, name, latitude + 0.0050, longitude + 0.0087, 14.6 from demo_center;
    insert into membership_center (organization_id, membership_id, center_id)
        select org, d.id, c.id from demo_person d join demo_center c on d.center is null or d.center = c.n;
    insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, token_hash,
                        connected_at, last_seen_at, created_by, created_at)
        select d.device_id, org, d.id, 'Teléfono de ' || split_part(d.name, ' ', 1), 'full', sha256(gen_random_uuid()::text::bytea),
               now() - interval '70 days', sha256(gen_random_uuid()::text::bytea), now() - interval '70 days', now(),
               (select user_id from membership where id = admin), now() - interval '70 days'
        from demo_person d where device_id is not null;
    select id into boss from demo_person where role = 'supervisor';
    select id into lab from demo_person where role = 'lab';

    -- Territory: two rows of three quadrants, each with four blocks
    create temporary table demo_area on commit drop as
        select c.n, c.id as center_id, q, b, gen_random_uuid() as id, c.latitude + (q / 3) * 0.0052 as south,
               c.longitude + (q % 3) * 0.0060 as west, 0.0048::float as tall, 0.0056::float as broad
        from demo_center c, generate_series(0, 5) q, generate_series(0, 4) b;
    update demo_area set south = south + 0.0002 + ((b - 1) / 2) * 0.0023, west = west + 0.0002 + ((b - 1) % 2) * 0.0027,
        tall = 0.0021, broad = 0.0025 where b > 0;
    insert into area (id, organization_id, center_id, kind, code, created_at)
        select id, org, center_id, 'quadrant', format('D%s-C%s', n, q + 1), now() - interval '75 days' from demo_area where b = 0;
    insert into area (id, organization_id, center_id, kind, quadrant_id, code, created_at)
        select x.id, org, x.center_id, 'block', o.id, format('D%s-C%s-M%s', x.n, x.q + 1, x.b), now() - interval '75 days'
        from demo_area x join demo_area o on o.n = x.n and o.q = x.q and o.b = 0 where x.b > 0;
    insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by, created_at)
        select org, id, 1, jsonb_build_array(jsonb_build_array(jsonb_build_array(w, s), jsonb_build_array(e, s),
                   jsonb_build_array(e, n1), jsonb_build_array(w, n1), jsonb_build_array(w, s))),
               tall * 111195 * broad * 104900, 2 * (tall * 111195 + broad * 104900), admin, now() - interval '75 days'
        from (select *, round(west::numeric, 6) as w, round((west + broad)::numeric, 6) as e, round(south::numeric, 6) as s,
                     round((south + tall)::numeric, 6) as n1 from demo_area) x;

    create temporary table demo_point on commit drop as
        select gen_random_uuid() as id, x.n, x.center_id, x.q, x.id as block_id, i,
               format('D%s-%s%s', x.n, x.q + 1, lpad((i + 1)::text, 2, '0')) as code,
               round((x.south + x.tall * (0.2 + 0.6 * random()))::numeric, 6)::float as latitude,
               round((x.west + x.broad * (0.2 + 0.6 * random()))::numeric, 6)::float as longitude,
               -- Some places have many more eggs than others.
               (array[18, 55, 30, 85, 24, 42])[x.q + 1] * (0.6 + 0.8 * random()) as eggs,
               (select d.id from demo_person d where d.center = x.n and d.turn = x.q % (case x.n when 1 then 3 else 2 end)) as person_id,
               (select d.device_id from demo_person d where d.center = x.n and d.turn = x.q % (case x.n when 1 then 3 else 2 end)) as device_id
        from demo_area x join generate_series(0, 5) i on x.b = 1 + i % 4;
    insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude, block_id, created_at)
        select id, org, center_id, code, format('Calle %s %s', names[1 + (q * 3 + i) % 8], 10 + q * 20 + i * 7), latitude,
               longitude, block_id, now() - interval '74 days' from demo_point;
    insert into spot_change (id, organization_id, sampling_point_id, event, latitude, longitude, created_by, created_at)
        select gen_random_uuid(), org, id, 'created', latitude, longitude, admin, now() - interval '74 days' from demo_point;

    -- The days of each quadrant: ten weeks, and the next one
    create temporary table demo_day on commit drop as
        select n, q, w, (select day from (
                   select d::date as day, row_number() over (order by d) - 1 as ahead, 1 as side
                   from generate_series(base, base + 6, interval '1 day') d where extract(isodow from d) < 6
                   union all
                   select d::date, -(row_number() over (order by d desc) - 1), -1
                   from generate_series(base - 6, base, interval '1 day') d where extract(isodow from d) < 6) x
               where ahead = turns[q + 1] limit 1) - 7 * w as day
        from generate_series(1, 2) n, generate_series(0, 5) q, generate_series(-1, 9) w;
    create temporary table demo_visit on commit drop as
        select gen_random_uuid() as id, gen_random_uuid() as assignment_id, p.id as point_id, p.n, p.center_id, p.q, p.i, d.w,
               d.day, p.person_id, p.device_id, p.latitude, p.longitude, p.eggs, random() as luck,
               row_number() over (partition by p.person_id, d.day order by p.q, p.i) as turn,
               null::timestamptz as at, null::uuid as workday_id, null::visit_result as result, null::integer as found
        from demo_point p join demo_day d on d.n = p.n and d.q = p.q;
    insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by, created_at)
        select assignment_id, org, center_id, point_id, person_id, day, (select user_id from demo_person where role = 'supervisor'),
               least(now(), day - interval '4 days') from demo_visit;
    -- Today half of the work is still to be done.
    delete from demo_visit where day > today or (day = today and i >= 3);
    -- And two ovitraps that nobody has come back to for weeks, as happens in the field.
    delete from demo_visit where w < 5 and q = 2 and i in (0, 1);
    update demo_visit set at = case when day < today then (day + time '08:20' + turn * interval '14 minutes') at time zone zone
        else greatest(now() - (7 - (q > 0)::integer * 3 - i) * interval '9 minutes', today::timestamp at time zone zone
             + turn * interval '10 seconds') end;
    create temporary table demo_workday on commit drop as
        select gen_random_uuid() as id, person_id, min(device_id::text)::uuid as device_id, day, min(at) as first, max(at) as last
        from demo_visit group by person_id, day;
    insert into workday (id, organization_id, device_id, membership_id, started_at, ended_at, received_at)
        select id, org, device_id, person_id, first - interval '6 minutes', case when day < today then last + interval '15 minutes' end,
               first from demo_workday;
    update demo_visit v set workday_id = w.id from demo_workday w where w.person_id = v.person_id and w.day = v.day;
    update demo_visit set result = case when w = 9 then 'installed' when luck < 0.07 then 'closed' when luck < 0.085 then 'damaged'
        when luck < 0.095 then 'lost' else 'collected' end::visit_result;
    -- Fewer eggs each week where there are releases, and a little more in the rest.
    update demo_visit set found = case when random() < 0.22 then 0 else least(170, 1 + round(eggs * (0.35 + 1.3 * random())
        * case when q in (1, 3) then 0.35 + w * 0.075 else 1.2 - w * 0.04 end)) end where result = 'collected';

    for r in select * from demo_visit order by at, id loop
        insert into visit (id, organization_id, center_id, point_id, assignment_id, workday_id, device_id, membership_id, result,
                           has_eggs, bag_code, trap_code, left_paddle, paddle_code, latitude, longitude, accuracy_m, device_time,
                           clock_offset_s, received_at, block_id)
        values (r.id, org, r.center_id, r.point_id, r.assignment_id, r.workday_id, r.device_id, r.person_id, r.result,
                case when r.result = 'collected' then r.found > 0 end,
                case when r.result = 'collected' then 'B-' || lpad(bag::text, 6, '0') end,
                case when r.result in ('installed', 'damaged', 'lost') then 'T-' || lpad(trap::text, 6, '0') end,
                r.result <> 'closed', case when r.result <> 'closed' then 'PA-' || lpad(paddle::text, 6, '0') end,
                -- A few were registered far from their point, for the page of what to review.
                r.latitude + (random() - 0.5) * 0.0001 + case when r.w < 2 and r.luck > 0.97 then 0.004 else 0 end,
                r.longitude + (random() - 0.5) * 0.0001, 4 + random() * 8, r.at, 0, r.at + interval '40 seconds',
                (select block_id from sampling_point where id = r.point_id));
        if r.result = 'collected' then bag := bag + 1; end if;
        if r.result in ('installed', 'damaged', 'lost') then trap := trap + 1; end if;
        if r.result <> 'closed' then paddle := paddle + 1; end if;
    end loop;
    insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude, accuracy_m)
        select org, workday_id, at + (next_at - at) * k / 10, latitude + (next_latitude - latitude) * least(1, k / 5.0),
               longitude + (next_longitude - longitude) * greatest(0, k / 5.0 - 1), 6
        from (select workday_id, at, latitude, longitude, lead(at) over o as next_at, lead(latitude) over o as next_latitude,
                     lead(longitude) over o as next_longitude
              from demo_visit where day > today - 21 window o as (partition by workday_id order by at, id)) x, generate_series(0, 9) k
        where next_at is not null
        on conflict do nothing;

    -- Laboratory. What arrived today is still in the field, and the last bags wait for their turn.
    insert into bag_receipt (visit_id, organization_id, received_by, received_at)
        select id, org, lab, at + interval '6 hours' from demo_visit where result = 'collected' and at < now() - interval '20 hours';
    insert into photo (id, organization_id, visit_id, width, height, created_by, created_at)
        select gen_random_uuid(), org, v.id, 800, 320, lab, v.at + interval '20 hours' from demo_visit v
        where result = 'collected' and at < now() - interval '20 hours' and (w > 0 or i > 1);
    insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by, counted_at, active_s)
        select gen_random_uuid(), org, v.id, f.id,
               coalesce((select array_agg(70 + floor(random() * 660)::integer) from generate_series(1, v.found)), '{}'),
               coalesce((select array_agg(70 + floor(random() * 180)::integer) from generate_series(1, v.found)), '{}'),
               lab, least(now(), v.at + interval '22 hours'), 30 + v.found * 2
        from demo_visit v join photo f on f.visit_id = v.id where v.w > 0 or v.i > 3;

    -- Releases in two quadrants of each center
    create temporary table demo_spot on commit drop as
        select gen_random_uuid() as id, x.n, x.center_id, x.q, o.id as quadrant_id, x.b,
               round((x.south + x.tall * 0.5)::numeric, 6)::float as latitude, round((x.west + x.broad * 0.5)::numeric, 6)::float as longitude
        from demo_area x join demo_area o on o.n = x.n and o.q = x.q and o.b = 0 where x.b > 0 and x.q in (1, 3);
    insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude, created_at)
        select id, org, center_id, quadrant_id, format('DL%s-%s%s', n, q + 1, b), latitude, longitude, now() - interval '74 days' from demo_spot;
    insert into spot_change (id, organization_id, release_point_id, event, latitude, longitude, created_by, created_at)
        select gen_random_uuid(), org, id, 'created', latitude, longitude, admin, now() - interval '74 days' from demo_spot;
    for c in select * from demo_center order by n loop
        for i in reverse 3..0 loop
            insert into capsule_lot (id, organization_id, center_id, code, strain, made_on, quantity, eggs_per_capsule, created_by, created_at)
            values (gen_random_uuid(), org, c.id, 'M-' || lpad(capsules::text, 6, '0'), 'wMel', base - 12 - i * 21, 1500,
                    200 + i * 10, boss, least(now(), base - 11 - i * 21));
            capsules := capsules + 1;
        end loop;
    end loop;
    create temporary table demo_release on commit drop as
        select gen_random_uuid() as plan_id, s.*, d.day, d.w, w.id as workday_id, w.person_id, w.device_id, w.last
        from demo_spot s join demo_day d on d.n = s.n and d.q = s.q
        left join demo_visit v on v.day = d.day and v.n = s.n and v.q = s.q and v.i = 0
        left join demo_workday w on w.id = v.workday_id where d.w < 9;
    insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, created_by, created_at)
        select x.plan_id, org, x.center_id, x.id, p.person_id, x.day, 60, boss, least(now(), x.day - interval '4 days')
        from demo_release x join demo_point p on p.n = x.n and p.q = x.q and p.i = 0;
    insert into release (id, organization_id, center_id, point_id, plan_id, workday_id, device_id, membership_id, lot_id, quantity,
                         skipped, latitude, longitude, accuracy_m, device_time, clock_offset_s, received_at)
        select gen_random_uuid(), org, x.center_id, x.id, x.plan_id, x.workday_id, x.device_id, x.person_id,
               case when x.skip then null else l.id end, case when x.skip then null else 60 end,
               case when x.skip then 'weather'::release_skip end, x.latitude, x.longitude, 6, x.last + x.b * interval '3 minutes', 0,
               x.last + x.b * interval '3 minutes'
        from (select *, random() < 0.06 as skip from demo_release where workday_id is not null and day < today) x
        cross join lateral (select id from capsule_lot l where l.organization_id = org and l.center_id = x.center_id and l.made_on < x.day
                            order by made_on desc limit 1) l;

    -- Wolbachia tests: a round every week. The last one has no result, and the newest was not sent.
    -- Each quadrant tells its own story: one takes hold, one is on its way, one loses it.
    for r in select * from generate_series(8, 0, -1) w loop
        for c in select * from demo_center order by n loop
            if r.w > 0 then
                b_id := gen_random_uuid();
                insert into pcr_shipment (id, organization_id, center_id, code, laboratory, tracking, sent_on, created_by, created_at,
                                          received_on, received_by, received_at, asks_dengue)
                values (b_id, org, c.id, 'E-' || lpad(shipment::text, 6, '0'), 'Laboratorio Demo', 'GUIA-' || shipment,
                        base - 7 * r.w + 1, lab, (base - 7 * r.w + 1)::timestamp at time zone zone,
                        base - 7 * r.w + 3, lab, (base - 7 * r.w + 3)::timestamp at time zone zone, true);
                shipment := shipment + 1;
            end if;
            for s in select distinct quadrant_id, q from demo_spot where n = c.n order by q loop
                a_id := gen_random_uuid();
                insert into pcr_sample (id, organization_id, center_id, quadrant_id, code, stage, collected_on, quantity, created_by, created_at, method)
                values (a_id, org, c.id, s.quadrant_id, 'W-' || lpad(sample::text, 6, '0'), 'larva', base - 7 * r.w, 30, lab,
                        (base - 7 * r.w)::timestamp at time zone zone, 'habitat_larvae');
                sample := sample + 1;
                continue when r.w = 0;
                insert into pcr_shipment_sample (shipment_id, sample_id, organization_id) values (b_id, a_id, org);
                continue when r.w = 1;
                insert into pcr_test (sample_id, attempt, organization_id, positive, negative, invalid, tested_on, recorded_by, recorded_at, shipment_id,
                                      ct, dengue, dengue_ct)
                select a_id, 1, org, k, 30 - k - bad, bad, base - 7 * r.w + 6, lab, (base - 7 * r.w + 6)::timestamp at time zone zone, b_id,
                       2100 + 35 * r.w + 60 * s.q, case when has_dengue then 'denv2' else 'negative' end::dengue_result,
                       case when has_dengue then 3140 end
                from (select greatest(1, least(29, round(30 * case s.q % 3
                                 when 0 then 0.25 + (8 - r.w) * 0.09                       -- takes hold
                                 when 1 then 0.10 + (8 - r.w) * 0.055                      -- on its way
                                 else case when r.w > 2 then 0.30 + (8 - r.w) * 0.115 else 0.34 end  -- lost again
                             end)))::integer as k,
                             (r.w = 4 and s.q = 1)::integer as bad,
                             r.w = 6 and s.q = 2 as has_dengue) x;
            end loop;
        end loop;
    end loop;

    -- Supplies: they arrive, people carry them, use them and bring back the rest
    create temporary table demo_supply (id uuid, name text, unit supply_unit, min_stock integer, expires boolean, arrived integer,
        weekly integer, used integer, lot_id uuid) on commit drop;
    insert into demo_supply (name, unit, min_stock, expires, arrived, weekly, used) values
        ('Papeletas (demo)', 'piece', 400, false, 1500, 30, 24), ('Bolsas con cierre (demo)', 'piece', 1200, false, 1500, 30, 22),
        ('Larvicida (demo)', 'gram', 1000, true, 6000, 100, 80), ('Guantes (demo)', 'package', 20, true, 120, 2, 2);
    update demo_supply set id = gen_random_uuid();
    insert into supply (id, organization_id, name, unit, min_stock, expires, created_at)
        select id, org, name, unit, min_stock, expires, now() - interval '72 days' from demo_supply;
    for c in select c.*, w.id as shelf from demo_center c join warehouse w on w.center_id = c.id order by n loop
        at := (base - 69)::timestamp at time zone zone + interval '9 hours';
        a_id := gen_random_uuid();
        for s in select * from demo_supply order by name loop
            b_id := gen_random_uuid();
            insert into supply_lot (id, organization_id, supply_id, code, maker_code, expires_on, created_at)
            values (b_id, org, s.id, 'L-' || lpad(lot::text, 6, '0'), 'FAB-' || lot, case when s.expires then base + c.n * 60 - 40 end, at);
            lot := lot + 1;
            update demo_supply set lot_id = b_id where id = s.id;
            insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, to_center_id, to_warehouse_id, created_by, happened_at)
            values (gen_random_uuid(), org, a_id, folio, 'entry', b_id, s.arrived, c.id, c.shelf, boss, at);
        end loop;
        folio := folio + 1;
        for r in select w, d.id as person from generate_series(8, 0, -1) w, demo_person d where d.center = c.n order by w desc, d.turn loop
            at := least(now(), (date_trunc('week', base::timestamp) - r.w * interval '7 days' + interval '7 hours 40 minutes') at time zone zone);
            a_id := gen_random_uuid();
            insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, from_center_id, from_warehouse_id,
                                        to_center_id, to_person_id, created_by, happened_at)
                select gen_random_uuid(), org, a_id, folio, 'hand_out', lot_id, weekly, c.id, c.shelf, c.id, r.person, boss, at from demo_supply;
            folio := folio + 1;
            continue when r.w = 0;
            at := at + interval '4 days 8 hours';
            a_id := gen_random_uuid();
            insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, from_center_id, from_person_id, created_by, happened_at)
                select gen_random_uuid(), org, a_id, folio, 'use', lot_id, used, c.id, r.person, boss, at from demo_supply;
            insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, from_center_id, from_person_id,
                                        to_center_id, to_warehouse_id, created_by, happened_at)
                select gen_random_uuid(), org, a_id, folio, 'give_back', lot_id, weekly - used, c.id, r.person, c.id, c.shelf, boss, at
                from demo_supply where weekly > used;
            folio := folio + 1;
        end loop;
        insert into stock_movement (id, organization_id, operation_id, folio, kind, lot_id, quantity, from_center_id, from_warehouse_id, reason, created_by, happened_at)
            select gen_random_uuid(), org, gen_random_uuid(), folio, 'loss', lot_id, 3, c.id, c.shelf, 'Se mojaron en el almacén', boss,
                   now() - interval '12 days' from demo_supply where unit = 'package';
        folio := folio + 1;
    end loop;

    -- Motorcycles
    for p in select d.*, c.id as center_id, row_number() over (order by d.center, d.turn) as k
             from demo_person d join demo_center c on c.n = d.center loop
        a_id := gen_random_uuid();
        insert into motorcycle (id, organization_id, center_id, plate, name, first_odometer, registered_on, service_km, service_days, created_by, created_at)
        values (a_id, org, p.center_id, 'DEMO-' || p.k, 'Moto ' || p.k, 8000 + p.k * 1000, base - 70, 3000, 90, boss, now() - interval '70 days');
        insert into motorcycle_loan (id, organization_id, motorcycle_id, folio, membership_id, given_at, given_by, given_odometer, given_note, terms)
        select gen_random_uuid(), org, a_id, loan, p.id, now() - interval '65 days', boss, 8000 + p.k * 1000, 'Con casco y chaleco', loan_terms
        from organization where organization_id = org;
        insert into signature (id, organization_id, paper, folio, side, membership_id, drawing, signed_at, captured_by)
        select gen_random_uuid(), org, 'loan', loan, x.side::signature_side, x.who, drawing, now() - interval '65 days', boss
        from (values ('gives', boss), ('receives', p.id)) x (side, who);
        loan := loan + 1;
        insert into fuel_load (id, organization_id, motorcycle_id, membership_id, device_id, milliliters, cost_cents, odometer, is_full, happened_at, received_at)
        select gen_random_uuid(), org, a_id, p.id, p.device_id, liters * 1000, liters * 2400, 8000 + p.k * 1000 + (9 - w) * (190 + p.k * 6), true, moment, moment
        from (select w, 5 + (w + p.k)::integer % 2 as liters,
                     ((base - w * 7 - 3)::timestamp + interval '17 hours') at time zone zone as moment from generate_series(8, 0, -1) w) x;
        if p.k < 4 then
            insert into motorcycle_service (id, organization_id, motorcycle_id, kind, done_on, odometer, cost_cents, note, created_by, created_at)
            values (gen_random_uuid(), org, a_id, 'maintenance', base - 30, 8000 + p.k * 1000 + 5 * (190 + p.k::integer * 6), 65000,
                    'Cambio de aceite y frenos', boss, now() - interval '30 days');
        end if;
    end loop;

    -- Incidents, from new to closed
    for r in select * from (values
        (1, 1, 'ovitrap', 'La ovitrampa apareció rota y sin agua', false, 1, 'open'),
        (2, 1, 'safety', 'Perros sueltos en la entrada de la calle', true, 2, 'assigned'),
        (3, 2, 'community', 'La vecina pide que la visita sea por la tarde', false, 3, 'assigned'),
        (4, 2, 'motorcycle', 'La moto tarda en encender por las mañanas', false, 6, 'open'),
        (5, 1, 'phone', 'La pantalla del teléfono está estrellada', false, 15, 'closed'),
        (6, 2, 'supplies', 'Faltaron bolsas para terminar la ruta', true, 22, 'closed'),
        (7, 1, 'community', 'Un vecino no permite la ovitrampa en su patio', false, 34, 'closed')) x (k, n, kind, note, urgent, days, state) loop
        a_id := gen_random_uuid();
        at := now() - r.days * interval '1 day' - interval '2 hours';
        insert into incident (id, organization_id, center_id, code, kind, description, latitude, longitude, accuracy_m, happened_at, reported_by,
                              device_id, received_at, is_urgent, assignee_id, closed_at)
        select a_id, org, t.center_id, 'I-' || lpad(incident_n::text, 6, '0'), r.kind::incident_kind, r.note, t.latitude, t.longitude, 7, at, t.person_id,
               t.device_id, at, r.urgent, case when r.state <> 'open' then boss end, case when r.state = 'closed' then at + interval '2 days' end
        from demo_point t where t.n = r.n and t.q = r.k % 6 and t.i = 0;
        incident_n := incident_n + 1;
        continue when r.state = 'open';
        insert into incident_event (id, organization_id, incident_id, step, assignee_id, created_by, created_at)
            values (gen_random_uuid(), org, a_id, 'assigned', boss, admin, at + interval '3 hours');
        continue when r.state <> 'closed';
        insert into incident_event (id, organization_id, incident_id, step, note, created_by, created_at)
            values (gen_random_uuid(), org, a_id, 'closed', 'Se resolvió con la persona y se dio seguimiento', boss, at + interval '2 days');
    end loop;

    insert into absence (id, organization_id, membership_id, kind, from_on, to_on, created_by)
        select gen_random_uuid(), org, id, 'vacation', base + 14, base + 18, boss from demo_person where email = 'ivan';

    -- Everything was signed, except what was handed out this week.
    insert into signature (id, organization_id, paper, folio, side, membership_id, drawing, signed_at, captured_by)
        select gen_random_uuid(), org, 'voucher', m.folio, x.side::signature_side, x.who, drawing, m.at, boss
        from (select sm.folio, min(sm.happened_at) as at, bool_or(sm.kind = 'hand_out') as is_out,
                     coalesce(min(sm.to_person_id::text), min(sm.from_person_id::text))::uuid as person
              from stock_movement sm where sm.organization_id = org and sm.happened_at < date_trunc('week', base::timestamp) at time zone zone
                and sm.lot_id in (select l.id from supply_lot l join demo_supply d on d.id = l.supply_id)
                and sm.kind in ('hand_out', 'use', 'give_back')
              group by sm.folio) m
        cross join lateral (values (case when m.is_out then 'receives' else 'gives' end, m.person),
                                   (case when m.is_out then 'gives' else 'receives' end, boss)) x (side, who);

    -- Dengue in people: a zone that receives releases, a zone that does not, and the municipality around them.
    update center set municipality = '09015' where organization_id = org;
    update area a set releases_start_on = base - 70, residents = 9800, households = 2900,
        people_source = 'Censo de ejemplo', people_year = 2020
        where a.organization_id = org and a.kind = 'quadrant'
          and a.id in (select id from demo_area where b = 0 and q % 3 = 0);
    update area a set is_control = true, residents = 11200, households = 3400,
        people_source = 'Censo de ejemplo', people_year = 2020
        where a.organization_id = org and a.kind = 'quadrant'
          and a.id in (select id from demo_area where b = 0 and q % 3 = 2);
    -- The monitoring phase of each quadrant, which says how often its traps mean to be read.
    update area a set phase = 'releasing'
        where a.organization_id = org and a.kind = 'quadrant'
          and a.id in (select id from demo_area where b = 0 and q % 3 = 0);
    update area a set phase = 'after'
        where a.organization_id = org and a.kind = 'quadrant'
          and a.id in (select id from demo_area where b = 0 and q % 3 = 1);
    -- Thirty weeks: alike before the releases, and fewer in the treated zone afterwards.
    insert into dengue_week (id, organization_id, area_id, week_start, epi_year, epi_week, cases, local_cases,
                             hospitalised, deaths, residents, source, case_kind, as_of, created_by)
        select gen_random_uuid(), org, a.id, base - 7 * w.n, extract(isoyear from base - 7 * w.n)::smallint,
               extract(week from base - 7 * w.n)::smallint, x.cases, greatest(0, x.cases - (w.n % 3 = 0)::integer),
               (x.cases / 4)::integer, 0, a.residents, 'health_authority', 'probable_or_confirmed', base, boss
        from generate_series(29, 0, -1) w (n)
        join area a on a.organization_id = org and a.kind = 'quadrant' and a.residents is not null
        cross join lateral (
            -- A season that repeats every five and a half weeks, so both windows of the
            -- comparison hold about the same season: what changes is the zone, not the calendar.
            select greatest(0, round(
                case when a.is_control or w.n >= 10 then 10 + 3 * sin(2 * pi() * w.n / 5.5)
                     else 3 + 1 * sin(2 * pi() * w.n / 5.5) end))::integer as cases) x;
    -- And the municipality, as the national open data publishes it: cases only, by municipality.
    insert into dengue_week (id, organization_id, municipality, week_start, epi_year, epi_week, cases, hospitalised,
                             deaths, source, case_kind, as_of, created_by)
        select gen_random_uuid(), org, '09015', base - 7 * w.n, extract(isoyear from base - 7 * w.n)::smallint,
               extract(week from base - 7 * w.n)::smallint, c.cases, (c.cases / 6)::integer, 0,
               'national_open_data', 'probable_or_confirmed', base - 14, boss
        from generate_series(29, 0, -1) w (n)
        cross join lateral (select greatest(0, round(120 + 45 * sin(w.n / 4.0)))::integer as cases) c;

    update organization set next_bag = bag, next_trap = trap, next_paddle = paddle, next_lot = lot, next_folio = folio,
        next_capsule_lot = capsules, next_pcr_sample = sample, next_pcr_shipment = shipment, next_incident = incident_n, next_loan = loan
        where organization_id = org;
end $$;
