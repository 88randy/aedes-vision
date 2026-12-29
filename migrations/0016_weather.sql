-- The weather of each day around the points of a center, brought by the server from a service.

-- One value for each corner of a grid of a twentieth of a degree, about five kilometers.
create table weather_day (
    organization_id uuid not null references organization,
    center_id uuid not null,
    -- Twentieths of a degree.
    latitude smallint not null check (latitude between -1800 and 1800),
    longitude smallint not null check (longitude between -3600 and 3600),
    day date not null,
    temperature real not null,
    lowest real not null,
    highest real not null,
    rain_mm real not null check (rain_mm >= 0),
    wind_kmh real not null check (wind_kmh >= 0),
    -- Degrees from the north of where the wind comes from.
    wind_from real not null check (wind_from between 0 and 360),
    -- A day that had not ended when it was brought is a forecast.
    is_forecast boolean not null,
    brought_at timestamptz not null default now(),
    primary key (organization_id, center_id, day, latitude, longitude),
    foreign key (organization_id, center_id) references center (organization_id, id)
);

alter table weather_day enable row level security, force row level security;
create policy tenant on weather_day using (organization_id = app_organization_id());
grant select, insert, update on weather_day to aedes_app;
