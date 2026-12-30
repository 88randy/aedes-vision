-- Where Firebase finds each phone, to tell it that something is new. Never what it says.
alter table device add push_id text check (length(push_id) between 1 and 512);
grant update (push_id) on device to aedes_app;
