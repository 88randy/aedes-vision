// The same application for another country: its time, its money, its units and its logo.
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

test("each organization works with what its country uses", async () => {
  await server.createAdmin("Programa Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");

  // One thing at a time.
  const steps = page.locator(".first-steps");
  await steps.getByText("Quién sale a campo").waitFor();
  expect(await steps.getByRole("link").allTextContents()).toEqual([
    "Ir a Centros",
  ]);
  await shot(page, "region-first-steps");

  // The country fills in the rest.
  await page.getByRole("link", { name: "Organización", exact: true }).click();
  await page.getByRole("link", { name: "Datos generales" }).click();
  await page.getByLabel("Nombre").fill("Programa Andino");
  await page.getByLabel("País").selectOption({ label: "Colombia" });
  expect(await page.getByLabel("Moneda").inputValue()).toBe("COP");
  expect(await page.getByLabel("Zona horaria").inputValue()).toBe(
    "America/Bogota",
  );
  await page.getByLabel("La semana empieza en").selectOption("1");
  await shot(page, "region-organization");
  await page.getByRole("button", { name: "Guardar datos" }).click();
  await page.locator(".bar").getByText("Programa Andino").waitFor();
  const home = () => page.evaluate(() => document.documentElement.dataset.home);
  expect(await home()).toStartWith("-7");

  // Any picture becomes a small PNG.
  const picture = await page.screenshot({ type: "jpeg" });
  await page.locator("input[type=file]").setInputFiles({
    name: "logo.jpg",
    mimeType: "image/jpeg",
    buffer: picture,
  });
  await page.locator(".bar img.logo").waitFor();
  await page.getByRole("button", { name: "Quitar" }).waitFor();
  expect(
    await page
      .locator(".bar img.logo")
      .evaluate((image: HTMLImageElement) => image.decode().then(() => true)),
  ).toBe(true);
  await shot(page, "region-logo");

  // A center can be in another time zone, and open its map somewhere else.
  await page.getByRole("link", { name: "Centros" }).click();
  await page.getByRole("button", { name: "Agregar centro" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill("Leticia");
  await panel.getByLabel("Clave").fill("L-1");
  await panel.getByText("Lo propio de este centro").click();
  await panel.getByLabel("Zona horaria").selectOption("Pacific/Kiritimati");
  await panel.getByLabel("Puntos por persona al día").fill("12");
  await panel.getByLabel("Trabaja otros días que la organización").check();
  expect(await panel.locator(".chips .chip").allTextContents()).toEqual(
    "lun mar mié jue vie sáb dom".split(" "),
  );
  await panel.locator("home-map[data-ready]").waitFor();
  await panel.getByRole("button", { name: "Acercar" }).click();
  await panel.getByText("Abre como lo ves aquí").waitFor();
  await shot(page, "region-center");
  await panel.getByRole("button", { name: "Agregar centro" }).click();
  await page.getByRole("button", { name: "Leticia L-1" }).waitFor();

  // It is already tomorrow there, whatever the clock of this computer says.
  const there = new Intl.DateTimeFormat("sv-SE", {
    timeZone: "Pacific/Kiritimati",
  }).format();
  await page.getByRole("link", { name: "Motos" }).click();
  await page.getByRole("button", { name: "Agregar moto" }).click();
  await panel.getByLabel("Placa").fill("ABC-1");
  await panel.getByLabel("Marca y modelo").fill("Honda");
  await panel.getByLabel("Kilometraje actual").fill("12500");
  await panel.getByRole("button", { name: "Agregar moto" }).click();
  await page.getByText("12.500 km").first().waitFor();
  await page.getByRole("button", { name: "Registrar servicio" }).click();
  expect(await panel.getByLabel("Día").inputValue()).toBe(there);
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByRole("button", { name: "Registrar gasolina" }).click();
  await panel.getByLabel("Litros").fill("5.25");
  await panel.getByLabel("Importe").fill("84500");
  await panel.getByLabel("Kilometraje").fill("12600");
  await panel.getByRole("button", { name: "Registrar gasolina" }).click();
  await page.getByText("5,25 L").first().waitFor();
  await page.getByText("84.500").first().waitFor();
  await shot(page, "region-colombia");

  // Who operates the server adds another organization, with other units.
  await page.getByRole("button", { name: "Cambiar organización" }).click();
  await page.getByRole("button", { name: "Crear organización" }).click();
  await panel.getByLabel("Nombre").fill("Condado Sur");
  await panel.getByLabel("País").selectOption({ label: "Estados Unidos" });
  expect(await panel.getByLabel("Medidas").inputValue()).toBe("imperial");
  expect(await panel.getByLabel("Zona horaria").inputValue()).toBe(
    "America/New_York",
  );
  expect(await panel.getByLabel("Idioma").inputValue()).toBe("en");
  await shot(page, "region-create");
  await panel.getByRole("button", { name: "Crear organización" }).click();
  await page.locator(".bar").getByText("Condado Sur").waitFor();
  // And speaks its language.
  await page.getByRole("link", { name: "Organization", exact: true }).click();
  await page.getByRole("link", { name: "Settings" }).click();
  await page.getByText("feet", { exact: true }).waitFor();
  await page.locator("#distance").fill("300");
  await page.getByRole("button", { name: "Save settings" }).click();
  await page.getByText("Settings saved.").waitFor();
  await page.reload();
  await page.getByText("feet", { exact: true }).waitFor();
  expect(await page.locator("#distance").inputValue()).toBe("300");
  await shot(page, "region-imperial");
  await api(page, "/centers", { code: "S1", name: "South" });
  await page.reload();
  await page.getByRole("link", { name: "Inventory" }).click();
  await page.getByRole("link", { name: "Warehouses" }).click();
  await page.getByText("Main", { exact: true }).waitFor();

  expect(problems).toEqual([]);
}, 90_000);
