import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { choose, enterAsAdmin, menu, open, shot } from "./browser";
import { startPhone } from "./phone";
import { startServer } from "./server";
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

test("the web tells what happened, and the developers write to everyone", async () => {
  await server.createDeveloper("dani@example.test");
  await server.createAdmin("Salud Norte", "ana@example.test");
  const { page: ana, problems: ofAna } = await open(browser, server.url);
  await enterAsAdmin(ana, "ana@example.test");
  await ana.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const {
    mobile,
    tap,
    problems: ofPhone,
  } = await team(browser, ana, phone.url);
  await ana.reload();
  const bell = ana.getByRole("button", { name: /^Avisos/ });
  await bell.click();
  await ana.getByText("No hay avisos de los últimos 30 días.").waitFor();
  await ana.keyboard.press("Escape");

  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "dani@example.test");
  await menu(page, "Avisos").click();
  await page.getByText("Todavía no hay avisos").waitFor();
  await page.getByRole("button", { name: "Escribir aviso" }).click();
  const panel = page.getByRole("dialog");
  await panel
    .getByLabel("Aviso")
    .fill("Hoy a las 20:00 se actualiza. Puede fallar unos minutos.");
  await shot(page, "notices-write");
  await panel.getByRole("button", { name: "Enviar aviso" }).click();
  await page.getByText("0 de 2 lo vieron").waitFor();
  await shot(page, "notices-developer");

  // The phone hears of it by itself, and reports a problem.
  await mobile.getByText("Hoy a las 20:00 se actualiza").waitFor({
    timeout: 40_000,
  });
  await mobile.getByText("Equipo de desarrollo").waitFor();
  await shot(mobile, "notices-phone");
  await tap("Enterado");
  await tap("Reportar un problema");
  await mobile.getByRole("button", { name: "Accidente" }).click();
  await mobile.getByLabel("Qué pasó").fill("Se ponchó la moto.");
  await mobile.getByRole("button", { name: /Reportar|Guardar/ }).click();

  await ana.getByRole("button", { name: "Avisos, 2 sin ver" }).waitFor({
    timeout: 90_000,
  });
  await shot(ana, "notices-bell");
  await bell.click();
  await ana.getByText("Hoy a las 20:00 se actualiza").waitFor();
  await shot(ana, "notices-open");
  await ana.setViewportSize({ width: 390, height: 800 });
  await shot(ana, "notices-open-small");
  await ana.setViewportSize({ width: 1280, height: 720 });
  await ana.getByRole("link", { name: /Leo Paz reportó/ }).click();
  await ana.getByRole("heading", { name: "Accidente" }).waitFor();
  await ana.getByRole("button", { name: "Avisos", exact: true }).waitFor();

  await page.reload();
  await page.getByText("2 de 2 lo vieron").waitFor();
  await page.getByRole("button", { name: "Retirar" }).click();
  await panel.getByRole("button", { name: "Retirar aviso" }).click();
  await page.getByText("Ningún aviso coincide.").waitFor();
  await page.getByLabel("Estado").selectOption({ label: "Retirados" });
  await page.getByText("Retirado el").waitFor();

  // To one company only.
  await page.getByRole("button", { name: "Escribir aviso" }).click();
  await choose(panel, "Para", "Salud Norte");
  await panel.getByLabel("Aviso").fill("Ya quedó su cambio.");
  await panel.getByRole("button", { name: "Enviar aviso" }).click();
  await page.getByLabel("Estado").selectOption({ label: "Enviados" });
  await page.getByText("Ya quedó su cambio.").waitFor();
  expect([...problems, ...ofAna, ...ofPhone]).toEqual([]);
}, 240_000);
