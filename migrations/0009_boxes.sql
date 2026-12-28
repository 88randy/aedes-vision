-- An egg can be marked with a point or framed in a box. Boxes keep their corner in mark_x and mark_y.
-- Zero is a point, and null is a count made only with points.
alter table egg_count
    add column mark_width integer[] check (array_position(mark_width, null) is null),
    add column mark_height integer[] check (array_position(mark_height, null) is null),
    -- How long someone worked on it, without pauses.
    add column active_s integer check (active_s >= 0),
    add check ((mark_width is null) = (mark_height is null)),
    add check (mark_width is null or cardinality(mark_width) = cardinality(mark_x)),
    add check (mark_height is null or cardinality(mark_height) = cardinality(mark_x));
