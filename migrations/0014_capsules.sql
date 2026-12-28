-- What is released are capsules with mosquito eggs, not adult mosquitoes. Every quantity counts capsules.

alter table mosquito_lot rename to capsule_lot;
alter index mosquito_lot_by_center rename to capsule_lot_by_center;
alter table capsule_lot rename column emerged_on to made_on;
-- Nobody can tell the sex of an egg.
alter table capsule_lot drop column sex;
drop type mosquito_sex;
-- Empty until the maker says it. It is never guessed.
alter table capsule_lot add column eggs_per_capsule integer check (eggs_per_capsule between 1 and 1000000);
grant update (eggs_per_capsule) on capsule_lot to aedes_app;

alter table organization rename column next_mosquito_lot to next_capsule_lot;
alter type release_skip rename value 'dead' to 'damaged';
