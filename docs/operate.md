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

**3. Machine.** With Docker, 4 GB of memory, 10 GB of free disk, ports 80 and 443 open, and the domain pointing to it. As a user named `deploy` that can use Docker, create `~/aedes-vision` with:

| File         | Content                          |
| ------------ | -------------------------------- |
| `.env`       | `SITE=aedes.example.org`         |
| `server.env` | From `deploy/server.env.example` |
| `owner.env`  | From `deploy/owner.env.example`  |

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

**6. Development team.** Its first person is created on the machine:

```sh
cd ~/aedes-vision
docker compose run --rm -T owner create-developer dani@example.org "Dani" < password.txt && rm password.txt
```

The rest is done on the web. That account opens the development panel, which creates each company and gives a link for its first admin. In **Equipo** it adds other people of the team. If nobody of the team can enter:

```sh
docker compose run --rm -T owner allow-developer dani@example.org
docker compose run --rm -T owner deny-developer dani@example.org
```

## New version

1. `git tag v1.2.0 && git push origin v1.2.0`. The Release workflow publishes the image and the signed phone app.
2. Run the Deploy workflow with `1.2.0`. If the new version does not answer, the previous one returns by itself.
3. Download `aedes-vision.apk` from the release and upload it in the development panel, in **Versiones**. The server checks its signature. Send it to a test phone first, then to a company or to everyone.

To go back later, run Deploy with an earlier version. Migrations stay, so each one has to work with the version before it: add first, and remove one version later.

Each phone asks for its version every 15 minutes while the app is open. It downloads it with Wi-Fi, or with any network when it is required, and installs it outside the workday. Its data stays. With Android 12 or later it can install without asking, when the system allows it; otherwise the person confirms. The first time, Android asks to allow installing from this app.

If a version is bad, press **Detener envío**: the phones that are missing do not receive it. Android does not go back to an earlier version, so the ones that have it need a newer one with the correction.

New phones install the last version sent to everyone, from Organización, Teléfonos. Until then that page has none to offer.

## Street map

The server downloads it by itself: the world from far away (15 MB), and the streets around each center, in any country (about 30 MB for a large city). It looks around the points of each center and the place that someone marked for it, a moment after they are saved, and once every three months for the new streets. The file is the same for every organization, and each phone keeps a copy. A center without points or a place has no streets, and the interface says so to whoever administers.

It needs to reach `build.protomaps.com`. If it fails, the interface says so and it tries again, first in two minutes and then less often, up to once an hour. The reason is in `docker compose logs server`. Without internet, leave `MAP_TOOL=` empty in `server.env` and maps show the points alone. `MAP_SOURCE` changes the address of the file with the whole world.

It is served without signing in, and contains only public data from OpenStreetMap.

The search that places a center uses a list of cities that comes with the program. It is from [GeoNames](https://www.geonames.org) (CC BY 4.0), with names in Spanish from Natural Earth.

## Weather

`compose.yml` runs a copy of [Open-Meteo](https://github.com/open-meteo/open-meteo/blob/main/docs/getting-started.md), which reads public files from `openmeteo.s3.amazonaws.com`. That address has to be reachable. It costs nothing, and its guide allows commercial use. The credit to Open-Meteo on the page is part of the license of the data (CC BY 4.0), so it stays.

Its guide asks for 8 GB of memory and 100 GB of disk. That is for many places: with 50 places and 92 days we measured less than 100 MB of memory, besides the cache of the system, and about 150 MB of downloads. The cache on disk takes 2 GB from the beginning.

The first answer can take a minute. If it fails, the server tries again every 10 minutes, and the log says why.

The address `api.open-meteo.com` also works in `WEATHER_URL`, but it is only for non-commercial use, with a daily limit for each IP address. An empty `WEATHER_URL` turns the weather off.

## Notices on the phone

With the app open or in the background, a phone asks for news every minute and shows a notice by itself. Android stops a closed app, so only Firebase, a free service of Google, can reach it. It is told that something is new and for which phone, never what it says or whose it is.

1. In <https://console.firebase.google.com> create a project. It does not need Analytics.
2. Add an Android app with the package `mx.aedesvision.field` and download `google-services.json`. Skip the other steps, because the app already has them.
3. In Project settings, Service accounts, generate a new private key. Rename that file to `key.json`.
4. Put both files in the folder `firebase`, next to `compose.yml`: on the machine, `~/aedes-vision/firebase`. There, `chmod 700 ~/aedes-vision && chmod 644 ~/aedes-vision/firebase/*`, because the server reads them with another user.
5. Restart with `docker compose restart server`. The log says `phones hear at once through Firebase`, or what is wrong with the files.

`key.json` is a secret: whoever has it can send notices to every phone. It does not go in the repository or in a chat. If it leaks, delete it in the Google Cloud console and generate another. Without the files everything works, except for closed apps.

Each phone registers the next time that its app opens with signal, and needs the services of Google. If someone stops the app by force in the settings of Android, nothing arrives until they open it.

## Email

With a mail service, people recover their password by themselves, invitations arrive by email, and each person hears when their password changes. The notices of the bell also go by email when nobody saw them in ten minutes, or at once when they are urgent, together in one letter. Each person can turn that off in Mi cuenta. Without it everything works, and admins copy the links and send them.

Any service with SMTP works. In `server.env`:

| Variable    | Example                                                                       |
| ----------- | ----------------------------------------------------------------------------- |
| `MAIL_URL`  | `smtps://USER:PASSWORD@smtp.example.org` or `smtp://…:587?tls=required`       |
| `MAIL_FROM` | `Aedes Vision <avisos@example.org>`, an address that the service lets you use |
| `SITE_URL`  | `https://aedes.example.org`, where the links open                             |

When the service fails, notices wait for up to a day and then stay only on the web.

Special characters of the user and the password go encoded, like `%40` for `@`. The server does not start when a value is wrong, and does not send without encryption. Follow what the service says about SPF, DKIM and DMARC for your domain, or the letters end in spam.

Some hosting companies block port 25, and sometimes 465 and 587. If nothing arrives, `docker compose logs server` says why.

A link for a new password works once, for 30 minutes, and at most three leave in an hour for each person. It does not remove the second factor: who lost their phone still needs an admin.

## Backups

- **Database.** Use the backups of the managed service and check how far back they go. For an extra copy, `pg_dump` needs a role with `bypassrls` and `pg_read_all_data`. Without it, `pg_dump` stops with an error. Do not add `--enable-row-security`: it would write an empty copy without complaining.
- **Photos** and versions of the phone app. Bucket versioning.
- **`SECRET_KEY`**, the key of the phone app and the files of Firebase, outside the machine.

To restore, load the copy in a new database, change `DATABASE_URL` and `OWNER_DATABASE_URL`, and run `./deploy.sh` with the same version. In another PostgreSQL server, create the two roles first. When the owner has another name, use `pg_restore --no-owner --role NEW_OWNER`. Always add `--exit-on-error`. Rehearse it twice a year.

## When something happens

| Situation                                                                | What to do                                                                                                      |
| ------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- |
| Someone forgot their password                                            | They ask for a link when signing in, or an admin creates it in Organización, Personas                           |
| That person is the only admin                                            | The development team, in its panel, opens the company and creates the link                                      |
| That person belongs to several organizations, or to the development team | `docker compose run --rm -T owner reset-password ana@example.org < password.txt`                                |
| A phone was lost                                                         | Organización, Teléfonos, Desconectar. Unsent visits are lost with it                                            |
| The site does not answer                                                 | `docker compose ps` and `docker compose logs server`. `/health` also checks the database                        |
| Everyone is told to wait before signing in                               | The server sees all visitors with one address. Remove the AAAA record of the domain, or fix IPv6 on the machine |
| Logs                                                                     | `docker compose logs`, up to 100 MB for each service, without passwords or codes                                |

Routes are deleted after the days that each organization chooses in Ajustes, 90 at first. Copies of the database keep them until those copies expire.
