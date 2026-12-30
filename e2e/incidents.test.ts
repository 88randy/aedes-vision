import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, open, shot, menu, picked, until } from "./browser";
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

test("a problem is reported without signal, solved and answered", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const { mobile, tap, ...field } = await team(browser, page, phone.url);

  await mobile
    .getByRole("heading", { name: "Hoy no tienes visitas" })
    .waitFor({ timeout: 15_000 });
  await server.pause();
  await tap("Ayuda");
  await mobile.getByText("Visitar un punto").click();
  await mobile.getByText("Toca Guardar visita.").waitFor();
  await shot(mobile, "help-phone");
  await tap("Volver");
  await tap("Reportar un problema");
  await tap("Zona insegura");
  await mobile.getByLabel("Qué pasó").fill("Hay perros sueltos en la cuadra");
  await mobile.getByLabel("Es urgente").check();
  await shot(mobile, "m10-phone-report", { fullPage: true });
  await tap("Guardar reporte");
  await mobile.getByText("Reporte guardado").waitFor();
  await tap("Reportar un problema");
  await mobile.getByText("Por enviar", { exact: true }).waitFor();
  await mobile.goBack();
  await server.resume();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });

  await page.goto("/incidencias");
  await page.getByRole("link", { name: "I-000001" }).waitFor();
  const report = page.getByRole("button", { name: "Reportar incidencia" });
  const panel = page.getByRole("dialog");
  // Whoever uses the keyboard goes on from where they were.
  await report.click();
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await panel.waitFor({ state: "detached" });
  expect(await report.evaluate((b) => b === document.activeElement)).toBe(true);
  // The people who can solve it arrive late, and what was written stays.
  const list = "**/api/incidents/open?*";
  const late = Promise.withResolvers<void>();
  await page.route(list, async (route) => {
    await late.promise;
    await route.continue();
  });
  await page.reload();
  await report.click();
  await panel.getByLabel("De qué se trata").selectOption("Falta material");
  await panel.getByLabel("Qué pasó").fill("Se acabaron las bolsas");
  const arrived = page.waitForResponse(list);
  late.resolve();
  await (await arrived).finished();
  await page.waitForTimeout(300);
  expect(await panel.getByLabel("Qué pasó").inputValue()).toBe(
    "Se acabaron las bolsas",
  );
  await page.unroute(list);
  await shot(page, "m10-new");
  await panel.getByRole("button", { name: "Reportar incidencia" }).click();
  await page.getByRole("heading", { name: "Falta material" }).waitFor();
  await menu(page, "Incidencias").click();
  await page.getByRole("row", { name: /I-000002/ }).waitFor();
  expect(await page.getByText("Sin asignar").count()).toBe(2);
  await shot(page, "m10-list");
  await page.getByRole("searchbox").fill("perros");
  await page
    .getByRole("row", { name: /I-000002/ })
    .waitFor({ state: "detached" });
  await page.getByRole("row", { name: /I-000001/ }).waitFor();
  await page.getByRole("button", { name: "Quitar filtros" }).click();
  // What a list shows as chosen is what it looks for.
  const kind = page.getByLabel("De qué se trata");
  for (const wanted of ["Zona insegura", "Todos", "Zona insegura"])
    await kind.selectOption(wanted);
  await page.getByRole("button", { name: "Quitar filtros" }).click();
  await until(async () => (await kind.inputValue()) === "");
  await page.getByRole("row", { name: /I-000002/ }).waitFor();

  await page.getByRole("link", { name: "I-000001" }).click();
  await page.getByLabel("Comentario").fill("Ya hablé con la dueña");
  await picked(page, "Responsable").click();
  await page
    .locator(".picker:popover-open")
    .getByRole("option")
    .first()
    .click();
  await page.getByText(/^Quedó a cargo de/).waitFor();
  // Nothing of what was being written is lost.
  expect(await page.getByLabel("Comentario").inputValue()).toBe(
    "Ya hablé con la dueña",
  );
  await page.getByRole("button", { name: "Agregar comentario" }).click();
  await page.getByText("Ya hablé con la dueña").waitFor();
  await page.locator("point-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m10-detail", { fullPage: true });
  await page.getByRole("button", { name: "Resolver", exact: true }).click();
  await panel
    .getByLabel("Qué se hizo")
    .fill("La dueña los amarra por la mañana");
  // The answer of the server is never missed, even if someone tries to leave.
  let answer = () => {};
  const held = new Promise<void>((resolve) => {
    answer = resolve;
  });
  await page.route("**/steps", async (route) => {
    await held;
    await route.continue();
  });
  await panel.getByRole("button", { name: "Resolver incidencia" }).click();
  await page.keyboard.press("Escape");
  expect(await panel.getByRole("button", { name: "Cerrar" }).isDisabled()).toBe(
    true,
  );
  answer();
  await page.getByText("Resuelta", { exact: true }).waitFor();
  await panel.waitFor({ state: "detached" });
  await page.setViewportSize({ width: 390, height: 800 });
  await shot(page, "m10-small-detail", { fullPage: true });
  await page.goto("/incidencias");
  await page.getByRole("row", { name: /I-000002/ }).waitFor();
  expect(await page.getByRole("row", { name: /I-000001/ }).count()).toBe(0);
  await shot(page, "m10-small", { fullPage: true });
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(390);

  // The answer arrives with something new to send.
  await tap("Iniciar jornada");
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });
  await tap("Reportar un problema");
  await mobile.getByText(/^Resuelto: La dueña/).waitFor();
  await shot(mobile, "m10-phone-own", { fullPage: true });
  expect([...problems, ...field.problems]).toEqual([]);
}, 90_000);
