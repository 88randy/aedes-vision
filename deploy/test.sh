#!/bin/bash
# Rehearses production in containers: first deployment, sign in, a broken version, backup and restore.
# Needs Docker and the ports 80, 443 and 5000. Usage: docker build -t aedes-vision . && deploy/test.sh
set -euo pipefail
work=$(mktemp -d)
cp -r "$(dirname "$0")"/{compose.yml,caddy,deploy.sh} "$work"
cd "$work"
finish() {
  code=$?
  [ $code = 0 ] || VERSION=1.0.0 docker compose logs --tail 40 || true
  [ $code = 0 ] || sudo ss -ltnp '( sport = :80 or sport = :443 )' || true
  export VERSION=1.0.0
  docker compose down --volumes --timeout 1 > /dev/null 2>&1 || true
  docker rm --force --volumes aedes-test-registry > /dev/null 2>&1 || true
  rm -r "$work"
  exit $code
}
echo SITE=localhost > .env
export IMAGE=localhost:5000/aedes-vision COMPOSE_PROJECT_NAME=aedes-test
trap finish EXIT
step() { echo "== $*"; }

cat > server.env <<EOT
DATABASE_URL=postgres://aedes_server:server@postgres/aedes
SECRET_KEY=$(openssl rand -hex 32)
PHOTOS_URL=file:///photos
EOT
echo "OWNER_DATABASE_URL=postgres://boss:bo\$ss@postgres/aedes" > owner.env
cat > compose.override.yml <<'EOT'
services:
  # Machines of GitHub sometimes use the port 443 of 127.0.0.2 for something else.
  caddy:
    ports: !override ["127.0.0.1:80:80", "127.0.0.1:443:443"]
  server:
    tmpfs: ["/photos:mode=1777"]
  postgres:
    image: postgres:16
    environment: { POSTGRES_PASSWORD: postgres }
    healthcheck: { test: pg_isready -h 127.0.0.1 -U postgres, interval: 1s, retries: 60 }
EOT
sql() { docker compose exec -T postgres psql -v ON_ERROR_STOP=1 -qAtX "$@"; }

step "publish a good version and a broken one"
docker run --detach --name aedes-test-registry --publish 127.0.0.1:5000:5000 registry:2 > /dev/null
docker tag aedes-vision "$IMAGE:1.0.0"
printf 'FROM aedes-vision\nENV SECRET_KEY=broken\nENTRYPOINT ["/aedes-server", "nothing"]\n' | docker build --quiet --tag "$IMAGE:1.1.0" - > /dev/null
printf 'FROM aedes-vision\nHEALTHCHECK --interval=1s --retries=3 CMD ["/aedes-server", "nothing"]\n' | docker build --quiet --tag "$IMAGE:1.2.0" - > /dev/null
for version in 1.0.0 1.1.0 1.2.0; do
  for _ in 1 2 3 4 5; do docker push --quiet "$IMAGE:$version" > /dev/null && break; sleep 1; done
done

step "prepare the database as a managed service does, with an owner that is not a superuser"
VERSION=1.0.0 docker compose up --detach --wait postgres 2> log || { cat log; exit 1; }
sql -U postgres -c "create role boss login createrole password 'bo\$ss'" -c "create database aedes owner boss"
sql -U boss aedes -c "create role aedes_app nologin" -c "create role aedes_server login password 'server' in role aedes_app"

step "first deployment"
./deploy.sh 1.0.0 2> log || { cat log; exit 1; }
printf 'una clave larga de prueba' | docker compose run --rm -T owner create-admin "Centro Norte" ana@example.test "Ana" 2> /dev/null
password="una clave larga de prueba"
site() { curl --silent --insecure --output /dev/null --write-out '%{http_code}' "$@"; }
login() {
  site https://localhost/api/auth/login -H 'x-aedes: 1' -H 'content-type: application/json' \
    -d "{\"email\":\"ana@example.test\",\"password\":\"$password\"}"
}
[ "$(login)" = 200 ]
[ "$(site https://localhost/resultados)" = 200 ]
# The server downloads the map by itself, as a person without privileges and with a read-only disk.
for _ in $(seq 60); do
  map=$(site https://localhost/files/map.pmtiles)
  [ "$map" = 200 ] && break
  sleep 1
done
[ "$map" = 200 ]
[ "$(site http://localhost/)" = 308 ]
docker compose logs weather | grep "Server started" > /dev/null

step "a phone connects and receives its plan"
code=$(openssl rand -hex 32)
sql -U postgres aedes -c "
  insert into app_user (id, email, display_name) values (gen_random_uuid(), 'leo@example.test', 'Leo');
  insert into membership (id, organization_id, user_id, role)
    select gen_random_uuid(), organization_id, u.id, 'field' from organization, app_user u where u.email like 'leo%';
  insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
    select gen_random_uuid(), organization_id, id, 'Moto', 'visits', sha256('$code'), now() + interval '1 hour', user_id
    from membership where role = 'field'"
token=$(curl --silent --insecure https://localhost/api/devices/connect -H 'x-aedes: 1' \
  -H 'content-type: application/json' -d "{\"code\":\"$code\"}" | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
plan() { site https://localhost/api/field/snapshot -H "authorization: Bearer $token"; }
[ "$(plan)" = 200 ]

for version in 1.1.0 1.2.0; do
  step "version $version is broken, so the previous one stays"
  if ./deploy.sh $version > log 2>&1; then exit 1; fi
  grep -q "1.0.0 is still in production" log
  [ "$(login)" = 200 ]
done

step "an earlier version returns although the database is ahead, and brings its own Caddyfile"
sql -U postgres aedes -c "insert into _sqlx_migrations (version, description, success, checksum, execution_time)
  values (9999, 'from the future', true, 'x', 0)"
sed -i 's/encode zstd gzip/header x-test new/' caddy/Caddyfile
./deploy.sh 1.0.0 2> log || { cat log; exit 1; }
curl --silent --insecure --head https://localhost/ | grep -i "x-test: new" > /dev/null
# Versions that are not in use leave the disk.
[ "$(docker image ls --format '{{.Tag}}' "$IMAGE")" = 1.0.0 ]

step "the owner resets a password, and the server deletes what is old"
password="otra clave larga de prueba"
printf %s "$password" | docker compose run --rm -T owner reset-password ana@example.test 2> /dev/null
[ "$(login)" = 200 ]
sql -U postgres aedes -c "update session set expires_at = now() - interval '31 days'"
[ "$(sql -U aedes_server aedes -c "select count(*) from organization_ids()")" = 1 ]
docker compose restart server 2> /dev/null
docker compose up --detach --wait server 2> /dev/null
for _ in 1 2 3 4 5; do
  left=$(sql -U postgres aedes -c "select count(*) from session")
  [ "$left" = 0 ] && break
  sleep 1
done
[ "$left" = 0 ]

step "the owner cannot make a backup that looks complete and is not"
if docker compose exec -T postgres pg_dump -U boss aedes > /dev/null 2> log; then exit 1; fi
grep -q "row-level security" log

step "back up and restore with another owner"
sql -U postgres -c "create role chief login password 'chief'"
sql -U postgres -c "create role backup login bypassrls password 'backup'" -c "grant pg_read_all_data to backup"
docker compose exec -T postgres pg_dump -U backup --format custom aedes > backup.dump
sql -U postgres -c "create database restored owner chief"
docker compose exec -T postgres pg_restore -U postgres --exit-on-error --no-owner --role chief -d restored < backup.dump
totals="select (select count(*) from organization), (select count(*) from membership), (select count(*) from _sqlx_migrations),
        (select count(*) from pg_class where relforcerowsecurity)"
[ "$(sql -U postgres aedes -c "$totals")" = "$(sql -U postgres restored -c "$totals")" ]
sed -i 's#@postgres/aedes#@postgres/restored#' server.env
echo "OWNER_DATABASE_URL=postgres://chief:chief@postgres/restored" > owner.env
./deploy.sh 1.0.0 2> log || { cat log; exit 1; }
[ "$(login)" = 200 ]
[ "$(plan)" = 200 ]
[ "$(sql -U aedes_server restored -c "select count(*) from organization_ids()")" = 1 ]
step "everything works"
