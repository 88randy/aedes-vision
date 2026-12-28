# Operate it

One machine with Docker runs the server and Caddy, which obtains the HTTPS certificate. PostgreSQL 16 and the photos live outside, so the machine can be replaced at any time.

`deploy/test.sh` rehearses everything below in containers: first deployment, a broken version, backup and restore. CI runs it on every pull request.

## First time

**1. Database.** Create a database in a managed PostgreSQL 16, and connect as its owner:

```sql
create role aedes_app nologin;
create role aedes_server login in role aedes_app;
\password aedes_server
```

The server connects as `aedes_server`, which owns nothing. It refuses to start with a role that could read across organizations.

**2. Photos.** Create a private bucket in any S3-compatible service, with versioning on, and a key limited to that bucket.

**3. Machine.** With Docker, 2 GB of memory, ports 80 and 443 open, and the domain pointing to it. As a user named `deploy` that can use Docker, create `~/aedes-vision` with:

| File         | Content                          |
| ------------ | -------------------------------- |
| `.env`       | `SITE=aedes.example.org`         |
| `server.env` | From `deploy/server.env.example` |
| `owner.env`  | From `deploy/owner.env.example`  |
| `files/`     | An empty folder                  |

Run `chmod 600 *.env`. Allow only this machine to connect to the database.

**4. GitHub.** In Settings, Environments:

| Environment  | Secrets                                                | Variables     |
| ------------ | ------------------------------------------------------ | ------------- |
| `release`    | `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD` |               |
| `production` | `DEPLOY_SSH_KEY`, `DEPLOY_KNOWN_HOSTS`                 | `DEPLOY_HOST` |

Limit both environments to tags `v*` and the `main` branch, and ask for an approval, because the repository is public.

Create the key of the phone app once. Keep the file and its password in two safe places: without them, phones cannot update the app and lose their unsent visits when it is installed again.

```sh
keytool -genkeypair -keystore aedes-vision.jks -alias aedes-vision -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Aedes Vision"
base64 -w0 aedes-vision.jks   # ANDROID_KEYSTORE_BASE64
```

**5. Publish and deploy** as described below. The image has to be readable from the machine: make the package public, or run `docker login ghcr.io` there.

**6. First organization.** On the machine:

```sh
cd ~/aedes-vision
docker compose run --rm -T owner create-admin "Organization" ana@example.org "Ana" < password.txt && rm password.txt
```

Repeat it for each organization. The rest is done from the web.

## New version

1. `git tag v1.2.0 && git push origin v1.2.0`. The Release workflow publishes the image and the signed phone app.
2. Run the Deploy workflow with `1.2.0`. If the new version does not answer, the previous one returns by itself.

To go back later, run Deploy with an earlier version. Migrations stay, so each one has to work with the version before it: add first, and remove one version later.

Phones install the update from Organización, Teléfonos, with the same code used the first time. Their data stays.

## Street map

Optional. Without it, maps show the points and no streets. Extract the working area from a [Protomaps daily build](https://maps.protomaps.com/builds/), using the west, south, east and north limits:

```sh
docker run --rm -v "$PWD/files:/files" protomaps/go-pmtiles extract \
  https://build.protomaps.com/20261201.pmtiles /files/new.pmtiles --bbox=-99.40,19.15,-98.90,19.60 --maxzoom=15
mv files/new.pmtiles files/map.pmtiles
```

It is served without signing in, and contains only public data from OpenStreetMap.

## Weather

Optional. `WEATHER_URL` and `WEATHER_KEY` in `server.env` turn it on, and `./deploy.sh` with the same version applies the change. The machine has to reach that address.

The free address of [Open-Meteo](https://open-meteo.com/en/pricing) is only for non-commercial use, with less than 10,000 requests a day. Any other use needs a paid plan, which has another address and a key. The credit to Open-Meteo on the page is part of its license (CC BY 4.0).

## Backups

- **Database.** Use the backups of the managed service and check how far back they go. For an extra copy, `pg_dump` needs a role with `bypassrls` and `pg_read_all_data`. Without it, `pg_dump` stops with an error. Do not add `--enable-row-security`: it would write an empty copy without complaining.
- **Photos.** Bucket versioning.
- **`SECRET_KEY`** and the key of the phone app, outside the machine.

To restore, load the copy in a new database, change `DATABASE_URL` and `OWNER_DATABASE_URL`, and run `./deploy.sh` with the same version. In another PostgreSQL server, create the two roles first. When the owner has another name, use `pg_restore --no-owner --role NEW_OWNER`. Always add `--exit-on-error`. Rehearse it twice a year.

## When something happens

| Situation                                                          | What to do                                                                                                      |
| ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- |
| Someone forgot their password                                      | An admin creates a new link in Organización, Personas                                                           |
| That person belongs to several organizations, or is the only admin | `docker compose run --rm -T owner reset-password ana@example.org < password.txt`                                |
| A phone was lost                                                   | Organización, Teléfonos, Desconectar. Unsent visits are lost with it                                            |
| The site does not answer                                           | `docker compose ps` and `docker compose logs server`. `/health` also checks the database                        |
| Everyone is told to wait before signing in                         | The server sees all visitors with one address. Remove the AAAA record of the domain, or fix IPv6 on the machine |
| Logs                                                               | `docker compose logs`, up to 100 MB for each service, without passwords or codes                                |

Routes are deleted after the days that each organization chooses in Ajustes, 90 at first. Copies of the database keep them until those copies expire.
