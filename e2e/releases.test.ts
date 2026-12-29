import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot } from "./browser";
import { startPhone } from "./phone";
import { startServer } from "./server";
import { streets } from "./streets";
import { team } from "./team";

let server: Awaited<ReturnType<typeof startServer>>;
let phone: Awaited<ReturnType<typeof startPhone>>;
let browser: Browser;

beforeAll(async () => {
  [server, phone, browser] = await Promise.all([
    startServer(),
    startPhone(),
    chromium.launch(),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await phone?.stop();
  await server?.stop();
});

test("capsules are planned, released without signal and counted", async () => {
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4326, -99.1332));
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const { center, mobile, tap, ...field } = await team(
    browser,
    page,
    phone.url,
  );
  const item = (kind: string, code: string, place: object) => ({
    id: crypto.randomUUID(),
    kind,
    code,
    center_id: kind === "quadrant" ? center : null,
    place,
    before: null,
  });
  const square = (west: number) => ({
    area: [
      [
        [west, 19.428],
        [west + 0.006, 19.428],
        [west + 0.006, 19.438],
        [west, 19.438],
        [west, 19.428],
      ],
    ],
  });
  await api(page, "/territory/save", {
    items: [
      item("quadrant", "C-1", square(-99.14)),
      item("quadrant", "C-2", square(-99.134)),
      item("release", "R-01", { spot: [-99.138, 19.43] }),
      item("release", "R-02", { spot: [-99.136, 19.435] }),
      item("release", "R-03", { spot: [-99.1332, 19.4326] }),
      item("release", "R-04", { spot: [-99.13, 19.436] }),
    ],
    decisions: {},
    reason: "",
  });

  await page.goto("/capsulas");
  await page.getByRole("button", { name: "Agregar lote" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Cuántas cápsulas").fill("5000");
  await panel.getByLabel("Huevos por cápsula").fill("25");
  await panel.getByLabel("Cepa (opcional)").fill("wAlbB");
  await shot(page, "m8-new-lot");
  await panel.getByRole("button", { name: "Agregar lote" }).click();
  await page.getByText("M-000001").waitFor();

  await page.getByRole("link", { name: "Liberaciones", exact: true }).click();
  await page.getByRole("link", { name: "Plan", exact: true }).click();
  await page.getByLabel("Elegir todos").check();
  await page.getByLabel("Persona").selectOption("Leo Paz");
  await page.getByLabel("Cápsulas por punto").fill("400");
  await page.locator("point-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m8-plan");
  await page.getByRole("button", { name: "Asignar liberaciones" }).click();
  await page
    .getByText(/^400, Leo Paz/)
    .nth(3)
    .waitFor();

  // The phone downloads the plan, and then the signal goes away.
  await mobile
    .getByRole("heading", { name: "4 liberaciones por hacer" })
    .waitFor({ timeout: 15_000 });
  await server.pause();
  await tap("Iniciar jornada");
  await shot(mobile, "m8-phone-home");
  const choose = async (code: string) => {
    await mobile.getByRole("button", { name: code }).click();
  };
  await choose("R-01");
  await tap("Liberé las cápsulas");
  await shot(mobile, "m8-phone-release");
  await tap("Guardar liberación");
  await mobile.getByText("Liberación guardada").waitFor();
  await choose("R-03");
  await tap("Liberé las cápsulas");
  await mobile.getByLabel("Lote").getByText("quedan 4,600").waitFor({
    state: "attached",
  });
  await mobile.getByLabel("Cuántas cápsulas").fill("350");
  await tap("Guardar liberación");
  await choose("R-04");
  await tap("No pude liberar");
  await tap("Lluvia o viento");
  await shot(mobile, "m8-phone-skip");
  await tap("Guardar liberación");
  await mobile
    .getByRole("heading", { name: "1 liberación por hacer" })
    .waitFor();
  await shot(mobile, "m8-phone-left");
  await server.resume();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });

  await page.getByRole("link", { name: "Semana", exact: true }).click();
  const released = page.getByRole("button", { name: /^Cápsulas liberadas/ });
  await released.first().waitFor();
  expect(await released.first().innerText()).toMatch(/750\s+2 liberaciones/);
  await page.locator("point-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m8-week", { fullPage: true });
  await page
    .getByRole("row", { name: /R-01/ })
    .getByRole("button", { name: "Anular" })
    .click();
  await panel.getByLabel("Motivo").fill("Se registró en otro punto");
  await panel.getByRole("button", { name: "Anular liberación" }).click();
  await page.getByText("Motivo: Se registró en otro punto").waitFor();
  expect(await released.first().innerText()).toMatch(/350\s+1 liberación/);
  await page.getByRole("link", { name: "Inventario", exact: true }).click();
  await page.getByRole("link", { name: "Cápsulas", exact: true }).click();
  await page
    .getByRole("row", { name: /M-000001/ })
    .getByText("4,650")
    .waitFor();
  await page.getByRole("button", { name: "25", exact: true }).click();
  await panel.getByLabel("Huevos por cápsula").fill("30");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await page.getByRole("button", { name: "30", exact: true }).waitFor();
  await shot(page, "m8-lots");
  await page.getByRole("link", { name: "Liberaciones", exact: true }).click();
  await released.first().getByText("10,500 huevos").waitFor();
  expect([...problems, ...field.problems]).toEqual([]);
}, 90_000);
