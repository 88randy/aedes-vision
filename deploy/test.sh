#!/bin/bash
# Rehearses production in containers: first deployment, sign in, a broken version, backup and restore.
# Needs Docker and the ports 80, 443 and 5000. Usage: docker build -t aedes-vision . && deploy/test.sh
set -euo pipefail
work=$(mktemp -d)
cp "$(dirname "$0")"/{compose.yml,Caddyfile,deploy.sh} "$work"
cd "$work"
mkdir files
finish() {
  code=$?
  [ $code = 0 ] || docker compose logs --tail 40 || true
  docker compose down --volumes --timeout 1 > /dev/null 2>&1 || true
  docker rm --force aedes-test-registry > /dev/null 2>&1 || true
  rm -r "$work"
  exit $code
}
export VERSION=1.0.0 SITE=localhost IMAGE=localhost:5000/aedes-vision COMPOSE_PROJECT_NAME=aedes-test
trap finish EXIT
step() { echo "== $*"; }

cat > server.env <<EOT
DATABASE_URL=postgres://aedes_server:server@postgres/aedes
SECRET_KEY=$(openssl rand -hex 32)
PHOTOS_URL=file:///photos
EOT
echo "OWNER_DATABASE_URL=postgres://boss:boss@postgres/aedes" > owner.env
cat > compose.override.yml <<'EOT'
services:
  server:
    tmpfs: ["/photos:mode=1777"]
  postgres:
    image: postgres:16
    environment: { POSTGRES_PASSWORD: postgres }
    healthcheck: { test: pg_isready -h 127.0.0.1, interval: 1s, retries: 60 }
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
docker compose up --detach --wait postgres 2> /dev/null
sql -U postgres -c "create role boss login createrole password 'boss'" -c "create database aedes owner boss"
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
[ "$(site https://localhost/files/map.pmtiles)" = 204 ]
[ "$(site http://localhost/)" = 308 ]

for version in 1.1.0 1.2.0; do
  step "version $version is broken, so the previous one stays"
  if ./deploy.sh $version > log 2>&1; then exit 1; fi
  grep -q "1.0.0 is still in production" log
  [ "$(login)" = 200 ]
done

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

step "back up and restore"
sql -U postgres -c "create role backup login bypassrls password 'backup'" -c "grant pg_read_all_data to backup"
docker compose exec -T postgres pg_dump -U backup --format custom aedes > backup.dump
sql -U postgres -c "create database restored owner boss"
docker compose exec -T postgres pg_restore -U postgres --exit-on-error -d restored < backup.dump
totals="select (select count(*) from organization), (select count(*) from membership), (select count(*) from _sqlx_migrations),
        (select count(*) from pg_class where relforcerowsecurity)"
[ "$(sql -U postgres aedes -c "$totals")" = "$(sql -U postgres restored -c "$totals")" ]
sed -i 's#@postgres/aedes#@postgres/restored#' server.env
docker compose up --detach --wait server 2> /dev/null
[ "$(login)" = 200 ]
step "everything works"
