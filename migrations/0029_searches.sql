-- Lists are searched here and not in the browser, so nothing is left out of a search.

-- Without capitals or accents, as `text::plain` in the domain.
create function plain_text(value text) returns text
language sql immutable parallel safe
return translate(lower(value), 'áâãàäåāăçćčéêèëēíîìïīıñóôõòöøōşšúûùüū', 'aaaaaaaaccceeeeeiiiiiinooooooossuuuuu');

-- Whether any of the texts has what someone wrote. Without anything written, all of them do.
create function is_found(wanted text, variadic texts text[]) returns boolean
language sql immutable parallel safe
return wanted is null or strpos(plain_text(array_to_string(texts, ' ')), plain_text(trim(wanted))) > 0;

create index incident_open on incident (organization_id, center_id, is_urgent, happened_at) where closed_at is null;
create index incident_closed on incident (organization_id, center_id, closed_at) where closed_at is not null;
