# aedes-vision

Ovitrap traceability for vector control programs: assign, visit, receive, count, see results.

- [Specification](docs/spec.md)
- [UI rules](docs/ui.md)
- [Operate it](docs/operate.md): deploy, go back, restore

## Run it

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
