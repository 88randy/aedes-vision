#!/bin/sh
# Puts a version in production: ./deploy.sh 1.2.0
# If it does not answer, the previous one returns. Migrations stay, so each one has to work with the previous version.
set -eu
cd "$(dirname "$0")"
new=${1:?which version}
touch .env
# Docker would create it for root.
mkdir -p firebase
previous=$(sed -n 's/^VERSION=//p' .env)

start() {
  VERSION=$1 docker compose up --detach --wait --wait-timeout 90 --remove-orphans &&
    VERSION=$1 docker compose exec -T caddy caddy reload --config /etc/caddy/Caddyfile
}

VERSION=$new docker compose --profile owner pull --quiet
if VERSION=$new docker compose run --rm owner && start "$new"; then
  # The other commands of docker compose need it too.
  sed -i '/^VERSION=/d' .env
  echo "VERSION=$new" >> .env
  docker image prune --force > /dev/null
  # Only this version and the one before stay on the disk.
  image=$(VERSION=$new docker compose config --images | sed -n "s/:$new\$//p" | head -n 1)
  docker image ls --format '{{.Repository}}:{{.Tag}}' "$image" |
    grep -vxF -e "$image:$new" -e "$image:${previous:-$new}" | xargs -r docker image rm > /dev/null || true
  echo "version $new is in production"
  exit
fi

VERSION=$new docker compose logs --tail 50 server
echo "version $new did not start" >&2
if [ -n "$previous" ]; then
  if start "$previous"; then
    echo "$previous is still in production" >&2
  else
    echo "$previous did not return either; see docker compose ps" >&2
  fi
fi
exit 1
