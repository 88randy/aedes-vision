# aedes-vision

Ovitrap traceability for vector control programs: assign, visit, receive, count, see results.

- [Specification](docs/spec.md)
- [UI rules](docs/ui.md)
- [Operate it](docs/operate.md): deploy, go back, restore

## Try it

Needs only Docker, with 15 GB of free disk. The first time it compiles everything.

```sh
docker compose up --build --detach --wait server
echo "a long password to try it" | docker compose run --rm -T owner create-admin "My company" admin@example.test "Admin"
echo "a long password to try it" | docker compose run --rm -T owner create-developer dev@example.test "Dev"
```

In the Command Prompt of Windows write `echo a long password to try it| docker …`, without quotes or a space before `|`, because it would add them to the password.

If the port 8080 is taken, write `PORT=3080` in a file named `.env` and use that one.

Open <http://localhost:8080>. `docker compose stop` keeps the data and `docker compose down --volumes` deletes it.

To see it working, add ten weeks of invented data in two centers, and the streets of Mexico City (32 MB). Reload the page after that.

```sh
echo "a long password to try it" | docker compose run --rm -T owner create-demo admin@example.test
docker compose run --rm map
```

`carla@example.test` (supervision) and `omar@example.test` (laboratory) enter with that password. For the streets of another place, write its limits in `.env`, for example `BBOX=-90.10,20.80,-89.40,21.20` (west, south, east, north).

## Change it

Needs Rust, [Trunk](https://trunkrs.dev), Bun and PostgreSQL 16. Copy `.env.example` to `.env`, fill it in and load it into the shell.

```sh
cargo run -p aedes-server -- migrate
psql "$OWNER_DATABASE_URL" -c "create role aedes_server login in role aedes_app" -c '\password aedes_server'
printf %s "$ADMIN_PASSWORD" | cargo run -p aedes-server -- create-admin "Organization" admin@example.test "Name"
printf %s "$ADMIN_PASSWORD" | cargo run -p aedes-server -- create-developer dev@example.test "Name"
(cd crates/ui && trunk build)
cargo run -p aedes-server -- serve
```

## Check it

```sh
cargo test                # needs DATABASE_URL with permission to create databases
bun install && bun test   # needs the server and the interface compiled
docker build -t aedes-vision . && deploy/test.sh   # rehearses production
```
