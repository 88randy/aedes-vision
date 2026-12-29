import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot, choose } from "./browser";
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

  await page.getByLabel("Elegir W-000001").check();
  await page.getByLabel("Elegir W-000002").check();
  await shot(page, "m9-samples");
  await page.getByRole("button", { name: "Enviar a laboratorio" }).click();
  await panel.getByLabel("Laboratorio").fill("Laboratorio estatal");
  await shot(page, "m9-ship");
  await panel.getByRole("button", { name: "Registrar envío" }).click();
  await page.getByText("Enviada, E-000001").first().waitFor();

  await page.getByLabel("Elegir W-000001").check();
  await page.getByLabel("Elegir W-000002").check();
  await page.getByRole("button", { name: "Capturar resultados" }).click();
  const answer = async (code: string, positive: string, negative: string) => {
    await panel.getByLabel(`${code}, con Wolbachia`).fill(positive);
    await panel.getByLabel(`${code}, sin Wolbachia`).fill(negative);
  };
  await answer("W-000001", "28", "9");
  await answer("W-000002", "25", "10");
  await panel.getByText("Son más de 30").waitFor();
  await answer("W-000002", "9", "21");
  await panel.getByText("3 inválidos").waitFor();
  await shot(page, "m9-results");
  await panel.getByRole("button", { name: "Guardar resultados" }).click();
  await page.getByText("Repetir 3 inválidos").waitFor();
  await shot(page, "m9-repeat");
  await page.getByRole("button", { name: "Con resultado" }).click();
  await page.getByText("30 %, 9 de 30").waitFor();

  await page.getByRole("link", { name: "Resultados" }).click();
  await page.getByRole("link", { name: "Wolbachia" }).click();
  await page.getByRole("row", { name: /C-1/ }).getByText("75.7 %").waitFor();
  // 37 of 67, and the 13 without a result apart.
  await page.getByRole("strong").filter({ hasText: "55.2 %" }).waitFor();
  expect(await page.getByText("Sin datos").count()).toBeGreaterThan(0);
  await shot(page, "m9-prevalence", { fullPage: true });
  await page.setViewportSize({ width: 390, height: 800 });
  await shot(page, "m9-small", { fullPage: true });
  const width = () => page.evaluate(() => document.documentElement.scrollWidth);
  expect(await width()).toBeLessThanOrEqual(390);
  await page.goto("/muestras");
  await page.getByText("W-000001").waitFor();
  await shot(page, "m9-small-samples", { fullPage: true });
  await page.getByLabel("Elegir W-000001").check();
  await page.getByRole("button", { name: "Capturar resultados" }).click();
  await panel.getByText("De 3").waitFor();
  await shot(page, "m9-small-results");
  expect(await width()).toBeLessThanOrEqual(390);
  expect(problems).toEqual([]);
}, 60_000);
