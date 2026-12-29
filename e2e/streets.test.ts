import { afterAll, beforeAll, expect, test } from "bun:test";
import { chmod, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
import { startServer } from "./server";
import { streets } from "./streets";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;
let tools: string;

beforeAll(async () => {
  tools = await mkdtemp(join(tmpdir(), "aedes-tool-"));
  // Instead of the program that downloads: it waits until the test says how it ends.
  await Bun.write(
    `${tools}/tool`,
    `#!/bin/sh
here=${tools}
case "$*" in *--region*) while [ ! -e $here/go ] && [ ! -e $here/broken ]; do sleep 0.1; done ;; esac
[ -e $here/broken ] && exit 1
case "$1" in extract) cp $here/map "$3" ;; merge) cp $here/map "$4" ;; esac
`,
  );
  await chmod(`${tools}/tool`, 0o755);
  await Bun.write(`${tools}/map`, streets(4.65, -74.08));
  [server, browser] = await Promise.all([
    startServer({ MAP_TOOL: `${tools}/tool` }),
    chromium.launch(),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
  await rm(tools, { recursive: true });
});

test("the streets of a new center arrive by themselves, and a failure can be tried again", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).click();
  await page.getByRole("button", { name: "Agregar centro" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill("Bogotá");
  await panel.getByLabel("Clave").fill("CO");
  await panel.getByText("Lo propio de este centro").click();
  await panel.locator("home-map[data-ready]").waitFor();
  await panel.getByRole("button", { name: "Acercar" }).click();
  await panel.getByText("Abre como lo ves aquí").waitFor();
  await panel.getByRole("button", { name: "Agregar centro" }).click();

  const coming = page.getByText("Descargando las calles de tu zona");
  await coming.waitFor();
  await shot(page, "streets-coming");
  await Bun.write(`${tools}/broken`, "");
  await page
    .getByText("No se pudieron descargar las calles de tu zona.")
    .waitFor();
  await shot(page, "streets-failed");

  await rm(`${tools}/broken`);
  await page.getByRole("button", { name: "Reintentar" }).click();
  await coming.waitFor();
  await Bun.write(`${tools}/go`, "");
  await page.getByText("Las calles ya están en el mapa").waitFor();
  await coming.waitFor({ state: "hidden" });
  expect(problems).toEqual([]);
}, 60_000);
