-- Alone in its file: a new value cannot be used until it is committed.
alter type visit_result add value 'installed';
alter type visit_result add value 'lost';
alter type visit_result add value 'removed';
