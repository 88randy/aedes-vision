// The field app in a browser, with its real storage and sending.
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort } from "./server";

const root = `${import.meta.dir}/..`;

export async function startPhone() {
  const data = await mkdtemp(join(tmpdir(), "aedes-phone-"));
  const listen = `127.0.0.1:${freePort()}`;
  const url = `http://${listen}`;
  const start = async () => {
    const child = Bun.spawn([`${root}/target/debug/examples/browser`], {
      env: { DATA: data, LISTEN: listen, WEB_DIR: `${root}/dist-field` },
      stdout: "inherit",
      stderr: "inherit",
    });
    for (let tries = 0; ; tries++) {
      const up = await fetch(url).then(
        (r) => r.ok,
        () => false,
      );
      if (up) return child;
      if (tries > 100 || child.exitCode !== null)
        throw new Error("the phone did not start");
      await Bun.sleep(50);
    }
  };
  let child = await start();
  const kill = async () => {
    child.kill("SIGKILL");
    await child.exited;
  };
  return {
    url,
    /** As when the battery runs out. */
    async restart() {
      await kill();
      child = await start();
    },
    async stop() {
      await kill();
      await rm(data, { recursive: true });
    },
  };
}
