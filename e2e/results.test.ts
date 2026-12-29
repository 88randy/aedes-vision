import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Route } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
import { collect } from "./seed";
import { startServer } from "./server";
import { streets } from "./streets";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("a week is read, reviewed and traced", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  // Recent enough to be in this week even on a Sunday, except the past ones.
  const ago = "1 minute";
  await collect(server.db, organization, [
    { bag: "B-000001", hasEggs: true, eggs: 30, ago },
    { bag: "B-000002", hasEggs: true, eggs: 10, ago, away: 0.002 },
    { bag: "B-000003", eggs: 0, ago },
    { bag: "B-000004", hasEggs: true, eggs: 0, ago },
    { bag: "B-000005", ago },
    { ago },
    ...[7, 14, 21, 35].map((days, i) => ({
      bag: `B-00001${i}`,
      hasEggs: true,
      eggs: 12 + i * 9,
      ago: `${days} days`,
    })),
  ]);
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4, -99.1));
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");

  // Two of four with eggs, and forty eggs between two.
  const withEggs = page.getByRole("button", { name: /^Ovitrampas con huevos/ });
  await withEggs.waitFor();
  expect(await withEggs.innerText()).toMatch(/50 %\s+2 de 4 contadas/);
  const density = page.getByRole("button", { name: /^Promedio de huevos/ });
  expect(await density.innerText()).toMatch(/20\s+40 huevos en 2 ovitrampas/);
  const rows = page.locator("main .rows li");
  expect(await rows.count()).toBe(6);
  await page.locator("point-map[data-ready]").waitFor();
  await page.getByText("© OpenStreetMap").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m5-results", { fullPage: true });
  await withEggs.click();
  expect(await rows.count()).toBe(2);
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Descargar" }).click();
  await page.getByRole("link", { name: "Descargar para Excel" }).click();
  const file = await Bun.file(await (await download).path()).text();
  expect(file).toContain("Código");
  expect(file.trim().split("\n").length).toBeGreaterThan(6);
  await page.getByRole("button", { name: "Cerrar" }).click();

  // The menu says how many visits need attention.
  await page.getByRole("link", { name: "Por revisar 2" }).click();
  const far = page
    .getByRole("listitem")
    .filter({ hasText: "metros del punto" });
  await far.waitFor();
  await shot(page, "m5-reviews");
  await far.getByRole("button", { name: "Está bien" }).click();
  await page.getByRole("link", { name: "Por revisar 1" }).waitFor();
  await page.getByRole("button", { name: "Anular visita" }).click();
  await page.getByLabel("Motivo").fill("Bolsa equivocada");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Anular visita" })
    .click();
  await page.getByText("Todo está revisado.").waitFor();

  await page.getByRole("link", { name: "Historial" }).click();
  await page.getByLabel("Código de la bolsa o del punto").fill("b-000002");
  await page.getByRole("button", { name: "Buscar" }).click();
  await page.getByText("Aceptó la distancia al punto").waitFor();
  await page.getByText("Contó: 10 huevos").waitFor();
  await shot(page, "m5-history");
  await page.getByLabel("Código de la bolsa o del punto").fill("P-3");
  await page.getByRole("button", { name: "Buscar" }).click();
  await page.getByText("Bolsa equivocada").waitFor();
  await page.getByText("Anulada", { exact: true }).waitFor();

  await page.getByRole("link", { name: "Resultados" }).click();
  await withEggs.waitFor();
  expect(await withEggs.innerText()).toContain("2 de 3 contadas");

  await page.getByRole("link", { name: "Visitas" }).click();
  await page.getByRole("link", { name: "Recorridos" }).click();
  await page.locator(".people button").first().click();
  await page.getByText("Inició jornada").waitFor();
  await page.locator("live-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m5-route");

  // A button with only an icon says its name, and Escape takes it away.
  await page.getByRole("link", { name: "Resultados" }).click();
  await page.getByRole("button", { name: "Semana anterior" }).hover();
  await page.locator(".tip", { hasText: "Semana anterior" }).waitFor();
  await page.keyboard.press("Escape");
  await page.locator(".tip").waitFor({ state: "hidden" });

  // While the data arrives there is the shape of it.
  const skeleton = page.getByRole("status", { name: "Cargando" });
  const late = async (route: Route) => {
    await skeleton.waitFor();
    await route.continue();
  };
  await page.route("**/api/settings", late, { times: 1 });
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("link", { name: "Ajustes" }).click();
  await page.getByLabel("La visita se guarda lejos").fill("300");
  await page.getByRole("button", { name: "Guardar ajustes" }).click();
  await page.getByText("Ajustes guardados.").waitFor();
  await shot(page, "m5-settings");
  // It leaves on its own.
  await page.getByText("Ajustes guardados.").waitFor({ state: "hidden" });
  // The photos of this test have no file.
  expect(problems.filter((p) => !p.includes("status of 5"))).toEqual([]);
}, 60_000);
