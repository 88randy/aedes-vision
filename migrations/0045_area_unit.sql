-- How a surface is written in reports: square kilometres (a quadrant) or hectares (a block), as
-- suppression programmes count males and ovitraps per hectare.
alter table organization
    add column area_unit text not null default 'square_kilometer'
        check (area_unit in ('hectare', 'square_kilometer'));
grant update (area_unit) on organization to aedes_app;
