-- Where the mosquitoes of a sample came from, and what each organization asks before saying that Wolbachia took
-- hold in a quadrant.

create type pcr_method as enum ('reared_eggs', 'trapped_adults', 'habitat_larvae');

alter table pcr_sample add column method pcr_method;
-- What was saved until today: a bag of an ovitrap means eggs that were raised, and the rest follows the stage.
update pcr_sample
   set method = case when visit_id is not null then 'reared_eggs'::pcr_method
                     when stage = 'adult' then 'trapped_adults'::pcr_method
                     else 'habitat_larvae'::pcr_method end;
alter table pcr_sample
    alter column method set not null,
    add constraint pcr_sample_bag_is_reared check (visit_id is null or method = 'reared_eggs');

create or replace view pcr_result with (security_invoker = true) as
    select s.id as sample_id, s.organization_id, s.center_id, s.quadrant_id, s.collected_on, s.quantity,
           coalesce(t.positive, 0)::integer as positive, coalesce(t.negative, 0)::integer as negative,
           s.quantity - coalesce(t.positive, 0)::integer - coalesce(t.negative, 0)::integer as pending,
           coalesce(t.attempts, 0)::integer as attempts,
           t.dengue, s.method
    from pcr_sample s
    left join lateral (
        select sum(positive) as positive, sum(negative) as negative,
               count(*) filter (where positive + negative + invalid > 0) as attempts,
               (array_agg(dengue order by attempt desc) filter (where dengue is not null))[1] as dengue
        from pcr_test where sample_id = s.id and voided_at is null
    ) t on true
    where s.voided_at is null;

-- The numbers of published programmes are only the default: each organization decides its own.
alter table organization
    add column wolbachia_threshold integer not null default 60 check (wolbachia_threshold between 1 and 100),
    add column wolbachia_periods integer not null default 3 check (wolbachia_periods between 1 and 12),
    add column wolbachia_sample_size integer not null default 22 check (wolbachia_sample_size between 1 and 1000),
    add column wolbachia_stale_weeks integer not null default 8 check (wolbachia_stale_weeks between 1 and 52);
grant update (wolbachia_threshold, wolbachia_periods, wolbachia_sample_size, wolbachia_stale_weeks)
    on organization to aedes_app;
