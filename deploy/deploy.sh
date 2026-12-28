#!/bin/sh
# Puts a version in production: ./deploy.sh 1.2.0
# If it does not answer, the previous one returns. Migrations stay, so each one has to work with the previous version.
set -eu
cd "$(dirname "$0")"
new=${1:?which version}
previous=$(cat version 2>/dev/null || true)

start() {
  VERSION=$1 docker compose up --detach --wait --wait-timeout 90 --remove-orphans
}

VERSION=$new docker compose --profile owner pull --quiet
if VERSION=$new docker compose run --rm owner && start "$new"; then
  echo "$new" > version
  docker image prune --force > /dev/null
  echo "version $new is in production"
  exit
fi

VERSION=$new docker compose logs --tail 50 server
echo "version $new did not start" >&2
if [ -n "$previous" ]; then
  start "$previous"
  echo "$previous is still in production" >&2
fi
exit 1
