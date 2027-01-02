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

/** Monday of the week that was `weeks` weeks ago, as the form takes it. */
// The day in the center's time zone, not in UTC: between midnight and 6am UTC the week of "today" in
// Mexico City is still yesterday's, and the server refuses a week that has not started there.
function weeksAgo(weeks: number) {
  const day = new Date(
    new Date().toLocaleDateString("en-CA", { timeZone: "America/Mexico_City" }),
  );
  day.setUTCDate(day.getUTCDate() - 7 * weeks);
  return day.toISOString().slice(0, 10);
}

test("a treated zone is compared with its control, week by week", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });
  const quadrants = ["C-1", "C-2"].map((code, i) => {
    const west = -99.14 + i * 0.006;
    return {
      id: crypto.randomUUID(),
      kind: "quadrant",
      code,
      center_id: center.id,
      place: {
        area: [
          [
            [west, 19.428],
            [west + 0.005, 19.428],
            [west + 0.005, 19.438],
            [west, 19.438],
            [west, 19.428],
          ],
        ],
      },
      before: null,
    };
  });
  await api(page, "/territory/save", {
    items: quadrants,
    decisions: {},
    reason: "",
  });

  await page.goto("/dengue");
  await page.getByRole("heading", { name: "Dengue en personas" }).waitFor();
  await page.getByText("Todavía no hay casos guardados").waitFor();
  const panel = page.getByRole("dialog");

  // C-1 receives the releases; C-2 is the comparison zone.
  const rows = page.getByRole("row");
  await rows.filter({ hasText: "C-1" }).getByRole("button").click();
  await panel.getByLabel("Primera liberación").fill(weeksAgo(2));
  await shot(page, "w72-study");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await rows.filter({ hasText: "C-2" }).getByRole("button").click();
  await panel.getByLabel("Es la zona de comparación, sin liberaciones").check();
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByRole("cell", { name: "Comparación" }).waitFor();

  // Four weeks in each zone: two before the first release and two after.
  const save = async (zone: string, weeks: number, cases: string) => {
    await page.getByRole("button", { name: "Agregar casos" }).click();
    await panel.getByLabel("Cuadrante").selectOption({ label: zone });
    await panel.getByLabel("Cualquier día de la semana").fill(weeksAgo(weeks));
    await panel.getByLabel("Casos", { exact: true }).fill(cases);
    await panel.getByLabel("Habitantes de la zona").fill("10000");
    if (zone === "C-1" && weeks === 4) await shot(page, "w72-week");
    await panel.getByRole("button", { name: "Guardar" }).click();
    await panel.waitFor({ state: "detached" });
  };
  for (const [weeks, one, two] of [
    [4, "10", "10"],
    [3, "10", "10"],
    [1, "2", "9"],
    [0, "2", "11"],
  ] as [number, string, string][]) {
    await save("C-1", weeks, one);
    await save("C-2", weeks, two);
  }

  // The zone fell by four fifths; the control did not move.
  await page.getByText("Cambio en C-1").waitFor();
  await page.getByText("\u221280 %").waitFor();
  await page.getByText("Cambio en C-2").waitFor();
  await page.getByText("100 por 100 000 → 20 por 100 000").waitFor();
  await page.getByText("2 semanas antes y 2 después").first().waitFor();
  await page
    .getByText("La app no calcula cuánto de la diferencia se debe a Wolbachia")
    .waitFor();
  await page.getByText("Lo comparte la autoridad de salud").first().waitFor();
  await page
    .getByRole("figure")
    .filter({ hasText: "C-1: casos por 100 000" })
    .waitFor();
  await shot(page, "w72-dengue", { fullPage: true });

  // The national file gives the municipality around the zones, never a quadrant.
  await page.goto("/centros");
  await page.getByRole("button", { name: "Centro Norte" }).click();
  await panel.getByText("Lo propio de este centro").click();
  await panel
    .getByLabel("Municipio de las estadísticas nacionales")
    .fill("Cuauhtémoc");
  await panel
    .locator('datalist option[value="Cuauhtémoc, Ciudad de México"]')
    .waitFor({ state: "attached" });
  await panel
    .getByLabel("Municipio de las estadísticas nacionales")
    .fill("Cuauhtémoc, Ciudad de México");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });

  await page.goto("/dengue");
  await page.getByRole("button", { name: "Importar archivo nacional" }).click();
  const head =
    "FECHA_ACTUALIZACION,ENTIDAD_RES,MUNICIPIO_RES,FECHA_SIGN_SINTOMAS,TIPO_PACIENTE,DEFUNCION,ESTATUS_CASO";
  const day = weeksAgo(5);
  const file = [
    head,
    `${weeksAgo(1)},09,015,${day},1,2,1`,
    `${weeksAgo(1)},09,015,${day},2,2,2`,
    `${weeksAgo(1)},09,015,${day},1,2,3`,
    `${weeksAgo(1)},23,005,${day},1,2,1`,
  ].join("\n");
  await panel.getByLabel("Archivo de datos abiertos").setInputFiles({
    name: "dengue_abierto.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(file),
  });
  await panel.getByRole("button", { name: "Importar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByText("Semanas guardadas: 1").waitFor();
  await page.getByText("Cuauhtémoc: casos").waitFor();
  await page
    .getByText("Datos abiertos nacionales, por municipio, no por cuadrante")
    .first()
    .waitFor();
  await page.getByText("El municipio es la geografía más fina").waitFor();
  await shot(page, "w72-municipality", { fullPage: true });

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  const wide = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(wide).toBeLessThanOrEqual(390);
  expect(problems).toEqual([]);
}, 120_000);
