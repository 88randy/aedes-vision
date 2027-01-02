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

test("a center shows its ground, its density and what it missed", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });

  // One quadrant with two blocks inside it, drawn on the map.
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
  const blocks = [crypto.randomUUID(), crypto.randomUUID()];
  const items = [
    {
      id: quadrant,
      kind: "quadrant",
      code: "C-1",
      center_id: center.id,
      place: { area: box(0, 0, 0.01, 0.01) },
      before: null,
    },
    {
      id: blocks[0],
      kind: "block",
      code: "C-1-M1",
      center_id: center.id,
      place: { area: box(0.001, 0.001, 0.003, 0.003) },
      before: null,
    },
    {
      id: blocks[1],
      kind: "block",
      code: "C-1-M2",
      center_id: center.id,
      place: { area: box(0.006, 0.006, 0.003, 0.003) },
      before: null,
    },
  ];
  await api(page, "/territory/save", { items, decisions: {}, reason: "" });
  // One release point, inside the first block only.
  await api(page, "/territory/save", {
    items: [
      {
        id: crypto.randomUUID(),
        kind: "release",
        code: "L-1",
        center_id: center.id,
        place: { spot: [west + 0.002, south + 0.002] },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });

  await page.goto("/cobertura");
  await page
    .getByRole("heading", { name: "Cobertura del territorio" })
    .waitFor();
  await page.getByText("Superficie del centro").waitFor();
  // Half of the blocks hold a release point, and nothing has been released yet.
  const rows = page.getByRole("row");
  const area = rows.filter({ hasText: "C-1" });
  await area.getByRole("cell", { name: "50 %", exact: true }).waitFor();
  await page.getByText("Sin plan", { exact: true }).waitFor();
  await page.getByText("Falta").first().waitFor();
  await page.getByText("Semanas desde la última liberación").waitFor();
  await shot(page, "w73-coverage", { fullPage: true });

  // People are saved with the source they came from; without it, nothing is saved.
  const panel = page.getByRole("dialog");
  await area.getByRole("button", { name: "Cambiar" }).click();
  await panel.getByLabel("Habitantes").fill("9000");
  await panel.getByLabel("Viviendas").fill("2700");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel
    .getByText("Hace falta al menos una cifra, con la fuente y el año")
    .waitFor();
  await panel.getByLabel("Fuente", { exact: true }).fill("Censo de ejemplo");
  await panel.getByLabel("Año de la fuente").fill("2020");
  await shot(page, "w73-people");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await page
    .locator(".figure", { hasText: "Habitantes del territorio" })
    .getByText("9,000", { exact: true })
    .waitFor();
  await page.getByText("2,700 viviendas").waitFor();
  await page.getByRole("cell", { name: "Censo de ejemplo, 2020" }).waitFor();

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page
    .getByRole("heading", { name: "Cobertura del territorio" })
    .waitFor();
  await page.waitForFunction(
    () => document.documentElement.scrollWidth <= innerWidth,
  );
  await shot(page, "w73-coverage-phone", { fullPage: true });
  expect(problems).toEqual([]);
}, 120_000);
