-- What gets slow after two years of work. Measured with 200 thousand visits: the history of a point went from 8 s
-- to 10 ms, and the paddles from 3 s to 3 ms.
set local lock_timeout = '5s';

create index egg_count_by_photo on egg_count (photo_id);
create index visit_by_person_center on visit (membership_id, center_id);
create index visit_supply_by_operation on visit_supply (operation_id) where operation_id is not null;

-- It uses array_to_string, which is stable. Declared as immutable, it could not be inlined.
alter function is_found(text, text[]) stable;

-- Starts from the visits, not from all the changes, so a page reads only its own rows. A note never leaves a paddle.
create or replace view paddle_stay with (security_invoker = true) as
    select c.id, c.organization_id, c.center_id, c.point_id, c.membership_id, c.paddle_code, c.happened_at as since,
           n.happened_at as until, n.result as ended_by, n.visit_id as ended_visit_id
    from visit c
    left join lateral (
        select * from (
            (select v.id, v.happened_at, v.result, v.id as visit_id from visit v
             where v.point_id = c.point_id and (v.happened_at, v.id) > (c.happened_at, c.id)
               and v.voided_at is null and v.result <> 'closed'
             order by v.happened_at, v.id limit 1)
            union all
            (select t.id, t.created_at, t.ended_by, null from trap_note t
             where t.point_id = c.point_id and (t.created_at, t.id) > (c.happened_at, c.id) and t.ended_by is not null
             order by t.created_at, t.id limit 1)
        ) first order by happened_at, id limit 1) n on true
    where c.left_paddle and c.voided_at is null and c.result <> 'closed';
