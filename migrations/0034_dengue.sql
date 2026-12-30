-- The same PCR can also look for dengue in a sample, and say how early each signal appeared (the Ct).

create type dengue_result as enum ('negative', 'positive', 'denv1', 'denv2', 'denv3', 'denv4', 'invalid');

alter table pcr_shipment add column asks_dengue boolean not null default false;

-- A Ct is kept in hundredths. With several positives it is the lowest one.
alter table pcr_test
    add column ct integer check (ct between 1 and 6000),
    add column dengue dengue_result,
    add column dengue_ct integer check (dengue_ct between 1 and 6000),
    drop constraint pcr_test_check,
    add constraint pcr_test_says_something check (positive + negative + invalid > 0 or dengue is not null),
    add constraint pcr_test_ct_of_positive check (ct is null or positive > 0),
    add constraint pcr_test_dengue_ct_of_positive
        check (dengue_ct is null or (dengue is not null and dengue not in ('negative', 'invalid')));

create or replace view pcr_result with (security_invoker = true) as
    select s.id as sample_id, s.organization_id, s.center_id, s.quadrant_id, s.collected_on, s.quantity,
           coalesce(t.positive, 0)::integer as positive, coalesce(t.negative, 0)::integer as negative,
           s.quantity - coalesce(t.positive, 0)::integer - coalesce(t.negative, 0)::integer as pending,
           coalesce(t.attempts, 0)::integer as attempts,
           t.dengue
    from pcr_sample s
    left join lateral (
        select sum(positive) as positive, sum(negative) as negative,
               count(*) filter (where positive + negative + invalid > 0) as attempts,
               (array_agg(dengue order by attempt desc) filter (where dengue is not null))[1] as dengue
        from pcr_test where sample_id = s.id and voided_at is null
    ) t on true
    where s.voided_at is null;
