-- Ovitrap indicators counted by block, the unit CENAPRECE's guide reports on.
--
-- A visit now remembers the block its point belonged to at the time. Moving a point to another block later
-- changes where its next readings count, and leaves the weeks already closed exactly as they were reported.

alter table visit add column block_id uuid;
alter table visit add constraint visit_block_is_of_the_organization
    foreign key (organization_id, block_id) references area (organization_id, id);

-- What was read until today belongs to the block each point sits in now, which is the only answer there is.
update visit v set block_id = p.block_id from sampling_point p where p.id = v.point_id and p.block_id is not null;

create index visit_by_block on visit (organization_id, block_id, device_time) where voided_at is null;
