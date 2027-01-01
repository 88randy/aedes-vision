import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot } from "./browser";
import { startServer } from "./server";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("a center shows its trap density, its reading and the phase of each quadrant", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });

  // One quadrant with one block inside it, drawn on the map.
  const west = -99.14;
  const south = 19.428;
  const box = (x: number, y: number, wide: number, tall: number) => [
    [
      [west + x, south + y],
      [west + x + wide, south + y],
      [west + x + wide, south + y + tall],
      [west + x, south + y + tall],
      [west + x, south + y],
    ],
  ];
  const quadrant = crypto.randomUUID();
  const block = crypto.randomUUID();
  await api(page, "/territory/save", {
    items: [
      {
        id: quadrant,
        kind: "quadrant",
        code: "C-1",
        center_id: center.id,
        place: { area: box(0, 0, 0.01, 0.01) },
        before: null,
      },
      {
        id: block,
        kind: "block",
        code: "C-1-M1",
        center_id: center.id,
        place: { area: box(0.001, 0.001, 0.005, 0.005) },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });
  // Two ovitraps in that block: neither has ever been read.
  await server.db`insert into sampling_point
      (id, organization_id, center_id, block_id, code, name, latitude, longitude)
    select gen_random_uuid(), ${organization}, ${center.id}, ${block}, v.code, 'Ovitrampa',
           19.4292, -99.1382
    from (values ('OV-1'), ('OV-2')) as v (code)`;

  await page.goto("/monitoreo");
  await page.getByRole("heading", { name: "Calidad del monitoreo" }).waitFor();
  await page.getByText("Trampas del centro").waitFor();
  await page.getByText("1.7 por km²").waitFor();
  const rows = page.getByRole("row");
  const area = rows.filter({ hasText: "C-1" });
  // Two traps over one square kilometre of ground, read by nobody.
  await area.getByRole("cell", { name: "2", exact: true }).first().waitFor();
  await area.getByRole("cell", { name: "Antes de liberar" }).waitFor();
  await area.getByRole("cell", { name: "7 días" }).waitFor();
  await page.getByRole("cell", { name: "Nunca se ha leído" }).first().waitFor();
  await shot(page, "w74-monitoring", { fullPage: true });

  // The phase says how often the traps of a quadrant mean to be read.
  const panel = page.getByRole("dialog");
  await area.getByRole("button", { name: "Cambiar" }).click();
  await panel
    .getByLabel("En qué fase está el cuadrante")
    .selectOption("established");
  await shot(page, "w74-phase");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await area.getByRole("cell", { name: "Establecido" }).waitFor();
  await area.getByRole("cell", { name: "28 días" }).waitFor();

  // An organization that works block by block reads its surfaces in hectares instead.
  await server.db`update organization set area_unit = 'hectare'`;
  await page.reload();
  await page.getByText("0.017 por ha").waitFor();
  await page.getByRole("columnheader", { name: "ha", exact: true }).waitFor();
  await page.getByRole("columnheader", { name: "Trampas por ha" }).waitFor();
  await server.db`update organization set area_unit = 'square_kilometer'`;

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.getByRole("heading", { name: "Calidad del monitoreo" }).waitFor();
  await page.waitForFunction(
    () => document.documentElement.scrollWidth <= innerWidth,
  );
  await shot(page, "w74-monitoring-phone", { fullPage: true });
  expect(problems).toEqual([]);
}, 120_000);
