// Starts the real server on a new database, the way production runs it.
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { $, SQL } from "bun";

const owner = new URL(
  process.env.DATABASE_URL ?? "postgres://postgres@127.0.0.1:5432/postgres",
);
const binary = `${import.meta.dir}/../target/debug/aedes-server`;

export const PASSWORD = "una frase larga de prueba";

/** Below the ports that Linux gives to outgoing connections, and really free. */
export function freePort(): number {
  const port = 20_000 + Math.floor(Math.random() * 12_000);
  try {
    Bun.listen({ hostname: "127.0.0.1", port, socket: { data() {} } }).stop();
    return port;
  } catch {
    return freePort();
  }
}

export async function startServer(settings: Record<string, string> = {}) {
  const name = `aedes_e2e_${crypto.randomUUID().replaceAll("-", "")}`;
  const login = `${name}_app`;
  const root = new SQL(owner.href);
  await root.unsafe(`create database ${name}`);
  const ownerUrl = new URL(owner);
  ownerUrl.pathname = name;
  const env = { ...process.env, OWNER_DATABASE_URL: ownerUrl.href };
  await $`${binary} migrate`.env(env).quiet();

  // The server signs in as a member of aedes_app, which has no other privilege.
  const secret = crypto.randomUUID();
  await root.unsafe(
    `create role ${login} login password '${secret}' in role aedes_app`,
  );
  const appUrl = new URL(ownerUrl);
  appUrl.username = login;
  appUrl.password = secret;

  const photos = await mkdtemp(join(tmpdir(), "aedes-photos-"));
  const files = await mkdtemp(join(tmpdir(), "aedes-files-"));
  const port = freePort();
  const url = `http://127.0.0.1:${port}`;
  const start = async () => {
    const child = Bun.spawn([binary, "serve"], {
      env: {
        ...process.env,
        DATABASE_URL: appUrl.href,
        SECRET_KEY: "07".repeat(32),
        SECURE_COOKIES: "false",
        FILES_DIR: files,
        PHOTOS_URL: `file://${photos}`,
        WEB_DIR: `${import.meta.dir}/../dist`,
        LISTEN: `127.0.0.1:${port}`,
        ...settings,
      },
      stdout: "inherit",
      stderr: "inherit",
    });
    for (let tries = 0; ; tries++) {
      if (
        await fetch(`${url}/health`).then(
          (r) => r.ok,
          () => false,
        )
      )
        return child;
      if (tries > 100 || child.exitCode !== null)
        throw new Error("the server did not start");
      await Bun.sleep(50);
    }
  };
  let child = await start();

  const db = new SQL(ownerUrl.href);
  return {
    url,
    db,
    /** Where the street map and the application go. */
    files,
    async createAdmin(organization: string, email: string) {
      const input = new Response(PASSWORD);
      const id =
        await $`${binary} create-admin ${organization} ${email} Persona < ${input}`
          .env(env)
          .text();
      return id.trim();
    },
    /** Someone of the development team, who belongs to no organization. */
    async createDeveloper(email: string) {
      const input = new Response(PASSWORD);
      await $`${binary} create-developer ${email} Dani < ${input}`.env(env);
    },
    /** No one can reach the server until it resumes. */
    async pause() {
      child.kill();
      await child.exited;
    },
    async resume() {
      child = await start();
    },
    async stop() {
      child.kill();
      await child.exited;
      await rm(photos, { recursive: true });
      await rm(files, { recursive: true });
      await db.end();
      await root.unsafe(`drop database ${name} with (force)`);
      await root.unsafe(`drop role ${login}`);
      await root.end();
    },
  };
}
