import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, choose, enterAsAdmin, open, shot, until } from "./browser";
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

test("mosquitoes are sampled, sent, tested and read by quadrant", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });
  const quadrants = ["C-1", "C-2", "C-3"].map((code, i) => {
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

  await page.goto("/muestras");
  const panel = page.getByRole("dialog");
  const add = async (quadrant: string, quantity: string) => {
    await page.getByRole("button", { name: "Agregar muestra" }).click();
    await choose(panel, "Cuadrante", quadrant);
    await panel.getByLabel("Cuántos mosquitos").fill(quantity);
    if (quadrant === "C-1") {
      await panel.locator("point-map[data-ready]").waitFor();
      await page.waitForTimeout(400);
      await shot(page, "m9-new");
    }
    await panel.getByRole("button", { name: "Agregar muestra" }).click();
    await panel.waitFor({ state: "detached" });
  };
  // The list can arrive while someone already fills in the next one, and it takes nothing away.
  await page.getByText("Agrega la primera muestra").waitFor();
  let arrive = () => {};
  const late = new Promise<void>((resolve) => (arrive = resolve));
  await page.route("**/api/pcr/samples?*", async (route) => {
    await late;
    await route.continue();
  });
  await add("C-1", "40");
  await page.getByRole("button", { name: "Agregar muestra" }).click();
  await choose(panel, "Cuadrante", "C-2");
  await panel.getByLabel("Cuántos mosquitos").fill("30");
  arrive();
  await page.getByText("W-000001").waitFor();
  expect(await panel.getByLabel("Cuántos mosquitos").inputValue()).toBe("30");
  await panel.getByRole("button", { name: "Agregar muestra" }).click();
  await panel.waitFor({ state: "detached" });
  await page.unrouteAll({ behavior: "wait" });
  await add("C-3", "10");
  await page.getByText("W-000003").waitFor();

  await page.getByLabel("Elegir W-000001").check();
  await page.getByLabel("Elegir W-000002").check();
  await shot(page, "m9-samples");
  await page.getByRole("button", { name: "Enviar a laboratorio" }).click();
  await panel.getByLabel("Laboratorio").fill("Laboratorio estatal");
  await panel.getByLabel("También buscar dengue").check();
  await shot(page, "m9-ship");
  await panel.getByRole("button", { name: "Registrar envío" }).click();

  // The shipment opens. It is followed there, with its papers and the list that travels.
  await page.getByRole("heading", { name: "E-000001" }).waitFor();
  await page.getByText("En camino").waitFor();
  await page.getByLabel("Agregar documento").setInputFiles({
    name: "Guía de paquetería.pdf",
    mimeType: "application/pdf",
    buffer: Buffer.from("%PDF-1.7 demo"),
  });
  await page.getByRole("link", { name: "Guía de paquetería" }).waitFor();
  await page.getByRole("button", { name: "Registrar llegada" }).click();
  await shot(page, "m9-arrival");
  await panel.getByRole("button", { name: "Registrar llegada" }).click();
  await page.getByText("En el laboratorio").waitFor();
  await shot(page, "m9-shipment", { fullPage: true });
  await page.getByRole("link", { name: "Lista para imprimir" }).click();
  await page.getByRole("heading", { name: "Envío de muestras" }).waitFor();
  await page.getByText("Wolbachia y dengue").waitFor();
  await shot(page, "m9-list", { fullPage: true });
  await page.goBack();

  await page.getByRole("button", { name: "Capturar resultados" }).click();
  const template = page.waitForEvent("download");
  await panel.getByRole("link", { name: "Descargar plantilla" }).click();
  const lines = (await Bun.file(await (await template).path()).text())
    .trim()
    .split("\n");
  expect(lines.map((line) => line.split(",")[0]).slice(1)).toEqual([
    "W-000001",
    "W-000002",
  ]);
  const fill = (rows: string[]) =>
    panel.getByLabel("Llenar desde un archivo").setInputFiles({
      name: "resultados.csv",
      mimeType: "text/csv",
      buffer: Buffer.from([lines[0], ...rows].join("\n")),
    });
  await fill([
    "W-000001,C-1,40,20,20,0,24.5371,DENV-2,30.1",
    "W-000002,C-2,30,99,1,",
    "W-9,,,1,1,",
  ]);
  await panel.getByText("Se llenaron 1 de 2 muestras").waitFor();
  await panel.getByText("las cantidades de W-000002 no suman 30").waitFor();
  await panel.getByText("W-9 no está en esta lista").waitFor();
  expect(await panel.getByLabel("W-000001, con Wolbachia").inputValue()).toBe(
    "20",
  );
  await shot(page, "m9-file");
  const answer = async (code: string, positive: string, negative: string) => {
    await panel.getByLabel(`${code}, con Wolbachia`).fill(positive);
    await panel.getByLabel(`${code}, sin Wolbachia`).fill(negative);
  };
  await answer("W-000001", "28", "9");
  await answer("W-000002", "25", "10");
  await panel.getByText("Son más de 30").waitFor();
  await answer("W-000002", "9", "21");
  // The file brought these. A Ct needs its positive.
  const ct = panel.getByLabel("W-000001, Ct Wolbachia");
  expect(await ct.inputValue()).toBe("24.53");
  expect(await panel.getByLabel("W-000001, dengue").inputValue()).toBe("denv2");
  await panel.getByLabel("W-000002, dengue").selectOption("negative");
  expect(await panel.getByLabel("W-000002, Ct dengue").isDisabled()).toBe(true);
  await ct.fill("99");
  await panel.getByRole("button", { name: "Guardar resultados" }).click();
  await panel.getByText("Revisa el Ct").waitFor();
  await ct.fill("24.5");
  await panel.getByText("3 inválidos").waitFor();
  await shot(page, "m9-results");
  await panel.getByRole("button", { name: "Guardar resultados" }).click();
  await page.getByText("Terminado").waitFor();
  await page.getByRole("link", { name: "W-000001" }).click();
  await page.getByText("Repetir 3 inválidos").waitFor();
  await page.getByText("Ct 24.5. Dengue: DENV-2, Ct 30.1").waitFor();
  await shot(page, "m9-sample", { fullPage: true });

  // A wrong result is taken back and waits again in its shipment.
  await page.goBack();
  await page.getByRole("link", { name: "W-000002" }).click();
  await page.getByRole("button", { name: "Deshacer resultado" }).click();
  await panel.getByLabel("Motivo").fill("Era de otra muestra");
  await panel.getByRole("button", { name: "Deshacer resultado" }).click();
  await page.getByText("Deshizo el resultado: Era de otra muestra").waitFor();
  await page.getByRole("link", { name: "Enviada, E-000001" }).click();
  await page.getByRole("button", { name: "Capturar resultados" }).click();
  await answer("W-000002", "9", "21");
  await panel.getByRole("button", { name: "Guardar resultados" }).click();
  await page.getByText("Terminado").waitFor();

  await page.goto("/envios");
  await page.getByRole("link", { name: "E-000001" }).waitFor();
  await shot(page, "m9-shipments");
  await page.goto("/muestras");
  await page.getByText("Repetir 3 inválidos").waitFor();
  await page.getByText("30 %, 9 de 30").waitFor();
  await shot(page, "m9-repeat");
  await page.getByLabel("Estado").selectOption("done");
  await until(async () => (await page.getByRole("row").count()) === 2);
  await page.getByText("30 %, 9 de 30").waitFor();

  // A sample that is done can still travel for dengue, and be answered with nothing else.
  await page.getByLabel("Dengue").selectOption("unknown");
  await page.getByLabel("Elegir W-000002").check();
  await page.getByRole("button", { name: "Capturar resultados" }).click();
  expect(await panel.getByLabel("W-000002, con Wolbachia").count()).toBe(0);
  await panel.getByLabel("W-000002, dengue").selectOption("negative");
  await shot(page, "m9-only-dengue");
  await panel.getByRole("button", { name: "Guardar resultados" }).click();
  await page.getByText("Ninguna muestra coincide").waitFor();

  await page.getByRole("link", { name: "Resultados" }).click();
  await page.getByRole("link", { name: "Wolbachia" }).click();
  await page
    .getByRole("row", { name: /C-1/ })
    .getByText("75.7 %")
    .first()
    .waitFor();
  // Each quadrant says where it stands, and the map wears the same colours.
  const one = page.getByRole("row", { name: /C-1/ });
  await one.getByText("Arriba del objetivo").waitFor();
  await one.getByText("Faltan 2 mediciones para llegar a 3").waitFor();
  await one.getByText("Adultos de trampa: 37").waitFor();
  await one
    .getByText("Última medición: Esta semana, 75.7 % de 37 mosquitos")
    .waitFor();
  await page
    .getByRole("row", { name: /C-2/ })
    .getByText("Debajo del objetivo")
    .waitFor();
  await page.getByRole("row", { name: /C-3/ }).getByText("Sin medir").waitFor();
  await page.getByText("Cuadrantes listos").waitFor();
  await page.locator("point-map[data-ready]").first().waitFor();
  // 37 of 67, and the 13 without a result apart.
  await page.getByRole("strong").filter({ hasText: "55.2 %" }).waitFor();
  await page.getByText("De 2 analizadas").waitFor();
  expect(await page.getByText("Sin datos").count()).toBeGreaterThan(0);
  await shot(page, "m9-prevalence", { fullPage: true });
  await page.setViewportSize({ width: 390, height: 800 });
  await shot(page, "m9-small", { fullPage: true });
  const width = () => page.evaluate(() => document.documentElement.scrollWidth);
  expect(await width()).toBeLessThanOrEqual(390);
  await page.getByRole("link", { name: "C-1" }).click();
  await page.getByText("W-000001").waitFor();
  expect(await page.getByText("W-000002").count()).toBe(0);
  await shot(page, "m9-small-samples", { fullPage: true });
  await page.getByLabel("Elegir W-000001").check();
  await page.getByRole("button", { name: "Capturar resultados" }).click();
  await panel.getByText("De 3").waitFor();
  await shot(page, "m9-small-results");
  expect(await width()).toBeLessThanOrEqual(390);
  await page.keyboard.press("Escape");
  await page.goto("/envios");
  await page.getByRole("link", { name: "E-000001" }).click();
  await page.getByText("Terminado").waitFor();
  await shot(page, "m9-small-shipment", { fullPage: true });
  expect(await width()).toBeLessThanOrEqual(390);
  expect(problems).toEqual([]);
}, 90_000);

test("a heat spell marks the weeks that follow it", async () => {
  await server.createAdmin("Centro Sur", "sol@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "sol@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CS",
    name: "Centro Sur",
  });
  const quadrant = crypto.randomUUID();
  await api(page, "/territory/save", {
    items: [
      {
        id: quadrant,
        kind: "quadrant",
        code: "C-1",
        center_id: center.id,
        place: {
          area: [
            [
              [-99.14, 19.428],
              [-99.135, 19.428],
              [-99.135, 19.438],
              [-99.14, 19.438],
              [-99.14, 19.428],
            ],
          ],
        },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });

  // The organization says what heat is; without that number nothing is ever marked.
  await page.goto("/ajustes");
  await page
    .getByLabel("Un día cuenta como calor cuando su máxima llega a")
    .fill("38");
  await page.getByLabel("Una medición se lee junto al calor hasta").fill("6");
  await page.getByRole("button", { name: "Guardar ajustes" }).click();
  await page.getByText("Ajustes guardados.").waitFor();
  await shot(page, "m9-heat-settings", { fullPage: true });

  // Three hot days a few days back, and a sample measured after them.
  await server.db`insert into heat_spell (organization_id, center_id, started_on, ended_on, highest, above_c)
    select organization_id, id, current_date - 9, current_date - 7, 43.6, 38 from center where id = ${center.id}`;
  const days: { today: string }[] = await server.db`
    select to_char((now() at time zone time_zone)::date, 'YYYY-MM-DD') as today from organization limit 1`;
  const today = days[0]?.today;
  await api(page, "/pcr/samples", {
    center_id: center.id,
    source: { quadrant },
    stage: "adult",
    collected_on: today,
    quantity: 40,
  });
  const listed = await page.request.get(
    `${new URL(page.url()).origin}/api/pcr/samples?center_id=${center.id}`,
  );
  const samples: { rows: { id: string }[] } = await listed.json();
  await api(page, "/pcr/tests", {
    tests: [
      {
        sample_id: samples.rows[0]?.id,
        positive: 30,
        negative: 10,
        invalid: 0,
      },
    ],
    tested_on: today,
  });

  await page.goto("/wolbachia");
  await page
    .getByRole("row", { name: /C-1/ })
    .getByText("Después de calor")
    .waitFor();
  await page.getByText(/Las semanas con fondo rayado/).waitFor();
  expect(await page.locator(".bar-slot.watched").count()).toBeGreaterThan(0);
  await shot(page, "m9-heat", { fullPage: true });
  expect(problems).toEqual([]);
}, 60_000);
