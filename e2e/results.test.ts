import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Route } from "playwright";
import {
  enterAsAdmin,
  open,
  shot,
  menu,
  print,
  choose,
  until,
} from "./browser";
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
  const [quadrant, block] = [crypto.randomUUID(), crypto.randomUUID()];
  await server.db`insert into area (id, organization_id, center_id, kind, quadrant_id, code)
    select ${quadrant}::uuid, organization_id, id, 'quadrant'::area_kind, null, 'C-1' from center
    union all select ${block}::uuid, organization_id, id, 'block', ${quadrant}::uuid, 'M-1' from center`;
  await server.db`insert into area_version (organization_id, area_id, revision, shape, area_m2, perimeter_m, created_by)
    select a.organization_id, a.id, 1,
           '[[[-99.14,19.39],[-99.12,19.39],[-99.12,19.41],[-99.14,19.41],[-99.14,19.39]]]', 1, 1, m.id
    from area a, membership m where m.role = 'admin'`;
  await server.db`update sampling_point set block_id = ${block} where code <> 'P-0'`;
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4, -99.1));
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");

  // Two of four with eggs, and forty eggs between two.
  const withEggs = page.getByRole("button", { name: /^Ovitrampas con huevos/ });
  await withEggs.waitFor();
  expect(await withEggs.innerText()).toMatch(
    /50 %\s+↓\s+antes 100 %\s+2 de 4 contadas/,
  );
  const density = page.getByRole("button", { name: /^Promedio de huevos/ });
  expect(await density.innerText()).toMatch(
    /20\s+↑\s+antes 12\s+40 huevos en 2 ovitrampas/,
  );
  const rows = page.locator("main ul.rows li");
  await until(async () => (await rows.count()) === 6);
  await page.locator("point-map[data-ready]").waitFor();
  await page.getByText("© OpenStreetMap").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m5-results", { fullPage: true });
  await withEggs.click();
  await until(async () => (await rows.count()) === 2);
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Descargar" }).click();
  await page.getByRole("link", { name: "Descargar para Excel" }).click();
  const file = await Bun.file(await (await download).path()).text();
  expect(file).toContain("Código");
  expect(file.trim().split("\n").length).toBeGreaterThan(6);
  await page.getByRole("button", { name: "Cerrar" }).click();

  // The menu says how many visits need attention.
  await page.getByRole("link", { name: "Por revisar 2" }).click();
  const far = page.getByRole("listitem").filter({ hasText: " m del punto" });
  await far.waitFor();
  await shot(page, "m5-reviews");
  // Its text is searched by the server, once the person stops writing.
  await page.getByRole("searchbox", { name: "Buscar visita" }).fill("nadie");
  await page.getByText("Ninguna visita coincide.").waitFor();
  await page.getByRole("button", { name: "Quitar filtros" }).click();
  await page.getByLabel("Qué revisar").selectOption("Lejos del punto");
  await page.waitForURL(/kind=far/);
  await far.getByRole("link").click();
  await page.locator("point-map[data-ready]").waitFor();
  await page.getByText("Donde se guardó").waitFor();
  await shot(page, "m5-review");
  await page.getByRole("button", { name: "Aprobar visita" }).click();
  // Nothing else is far, so the list says so, and without its filter there is one more.
  await page.getByText("Ninguna visita coincide.").waitFor();
  await page.getByRole("button", { name: "Quitar filtros" }).click();
  await page.locator(".rows .row").click();
  await page.getByRole("link", { name: "Por revisar 1" }).waitFor();
  await page
    .getByText("En campo vieron huevos y en el conteo no hay")
    .first()
    .waitFor();
  await page.getByRole("button", { name: "Anular visita" }).click();
  await page.getByLabel("Motivo").fill("Bolsa equivocada");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Anular visita" })
    .click();
  await page.getByText("Todo está revisado.").waitFor();

  await menu(page, "Historial").click();
  // Without a code, every visit is there, and several filters work together.
  const visits = page.locator("table.opens tbody tr:not(.day)");
  await visits.first().waitFor();
  const all = await visits.count();
  await shot(page, "h1-all", { fullPage: true });
  await page.getByRole("button", { name: /^Cuadrante/ }).click();
  await page.waitForTimeout(200);
  await shot(page, "h2-picker");
  await page.keyboard.press("Escape");
  // The same, by looking.
  await page.getByRole("button", { name: "Elegir en el mapa" }).click();
  await page.locator(".panel point-map[data-ready]").waitFor();
  await page.waitForTimeout(400);
  await shot(page, "h5-map");
  await page.locator(".panel canvas").click();
  await page.waitForURL(/quadrant=[0-9a-f-]{36}/);
  await choose(page, "Cuadrante", "Sin cuadrante");
  await page.getByLabel("Resultado").selectOption({ label: "Con huevos" });
  await page.waitForURL(/quadrant=none&finding=with_eggs/);
  await until(async () => (await visits.count()) < all);
  await shot(page, "h3-filtered");
  // Going back to the list finds it as it was.
  await visits.first().getByRole("link").click();
  await page.getByRole("heading", { name: "Qué pasó" }).waitFor();
  await shot(page, "h4-visit");
  await page.goBack();
  await page.getByRole("button", { name: "Cuadrante Sin cuadrante" }).waitFor();
  await page.getByRole("button", { name: "Quitar filtros" }).click();
  await until(async () => (await visits.count()) === all);
  await page.getByLabel("Estado").selectOption({ label: "Anuladas" });
  await page.getByText("Anulada", { exact: true }).waitFor();
  expect(await visits.count()).toBe(1);
  await page
    .getByLabel("Código del punto, la ovitrampa, la papeleta o la bolsa")
    .fill("b-000002");
  await page.getByRole("button", { name: "Buscar", exact: true }).click();
  await page.getByText("Aceptó la distancia al punto").waitFor();
  await page.getByText("Contó: 10 huevos").waitFor();
  await shot(page, "m5-history");
  await page
    .getByLabel("Código del punto, la ovitrampa, la papeleta o la bolsa")
    .fill("P-3");
  await page.getByRole("button", { name: "Buscar", exact: true }).click();
  await page.getByText("Bolsa equivocada").waitFor();
  await page.getByText("Anulada", { exact: true }).waitFor();

  await menu(page, "Resultados").click();
  await withEggs.waitFor();
  expect(await withEggs.innerText()).toContain("2 de 3 contadas");

  await menu(page, "Visitas").click();
  await menu(page, "Recorridos").click();
  await page.locator(".people button").first().click();
  await page.getByText("Inició jornada").waitFor();
  await page.locator("live-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m5-route");

  // The report opens with the last week that ended, and prints without the menu.
  await menu(page, "Resultados").click();
  await page.getByRole("link", { name: "Reporte" }).click();
  await page.getByRole("heading", { name: "Reporte semanal" }).waitFor();
  const eggs = page.locator(".figure", { hasText: "Promedio de huevos" });
  expect(await eggs.innerText()).toMatch(/12\s+12 huevos en total/);
  await page.getByText("Semana anterior: 21").waitFor();
  await page.getByRole("button", { name: "Periodo siguiente" }).click();
  await page.getByText("Este periodo no ha terminado").waitFor();
  await page.getByText("Semana anterior: 12").waitFor();
  await page.getByRole("cell", { name: "C-1" }).waitFor();
  await shot(page, "o1-report", { fullPage: true });
  const size = page.viewportSize();
  await page.setViewportSize({ width: 360, height: 740 });
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await shot(page, "o3-report-narrow", { fullPage: true });
  if (size) await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: "dark" });
  await print(page, "p4-report");
  await page.emulateMedia({ colorScheme: "light" });
  await page.getByRole("button", { name: "Mensual" }).click();
  await page.getByRole("heading", { name: "Reporte mensual" }).waitFor();
  await page.getByRole("button", { name: "Periodo siguiente" }).click();
  await page.getByText("Este periodo no ha terminado").waitFor();
  await page.emulateMedia({ media: "print" });
  expect(await page.locator(".bar").isVisible()).toBe(false);
  expect(await page.getByRole("button", { name: "Mensual" }).isVisible()).toBe(
    false,
  );
  await page.emulateMedia({ media: "screen" });

  // A button with only an icon says its name, and Escape takes it away.
  await menu(page, "Resultados").click();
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
  await menu(page, "Organización").click();
  await page.getByRole("link", { name: "Ajustes" }).click();
  await page.getByLabel("La visita se guarda lejos").fill("300");
  // The organization sets when a quadrant counts as established.
  await page.getByLabel("Un cuadrante está arriba del objetivo con").fill("70");
  await page
    .getByLabel("Mediciones seguidas para decir que ya se estableció")
    .fill("4");
  await page.getByRole("button", { name: "Guardar ajustes" }).click();
  await page.getByText("Ajustes guardados.").waitFor();
  await shot(page, "m5-settings");
  // It leaves on its own.
  await page.getByText("Ajustes guardados.").waitFor({ state: "hidden" });
  // The photos of this test have no file.
  expect(problems.filter((p) => !p.includes("status of 5"))).toEqual([]);
}, 60_000);
