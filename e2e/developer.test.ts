import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import {
  enterAsAdmin,
  open,
  openAccount,
  setUpSecondFactor,
  shot,
} from "./browser";
import { PASSWORD, startServer } from "./server";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("the development team creates a company, and its admin takes it from there", async () => {
  await server.createDeveloper("dani@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "dani@example.test");
  await page.getByText("Crea la primera empresa").waitFor();
  await shot(page, "dev-empty");

  await page.getByRole("button", { name: "Crear empresa" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre", { exact: true }).fill("Salud Norte");
  await panel.getByLabel("Nombre de la persona").fill("Ana Ruiz");
  await panel.getByLabel("Correo").fill("ana@example.test");
  await panel.getByRole("button", { name: "Crear empresa" }).click();
  const link = await panel.locator(".secret").innerText();
  await shot(page, "dev-link");
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await page.waitForURL("**/desarrollo/empresas/*");
  await page.getByRole("heading", { name: "Salud Norte" }).waitFor();
  await page.getByText("Invitación enviada").waitFor();
  await page.getByText("Sin administrador").waitFor();

  // The admin sets the password and lands on the first steps.
  const { page: ana, problems: ofAna } = await open(browser, server.url);
  await ana.goto(link);
  await ana
    .getByRole("heading", { name: "Te damos la bienvenida a Salud Norte" })
    .waitFor();
  await ana.getByLabel("Contraseña nueva").fill(PASSWORD);
  await ana.getByRole("button", { name: "Guardar contraseña" }).click();
  await setUpSecondFactor(ana);
  await ana.locator(".bar").getByText("Salud Norte").waitFor();
  await openAccount(ana);
  await ana.getByRole("link", { name: "Mi cuenta" }).waitFor();
  expect(await ana.getByText("Panel de desarrollo").count()).toBe(0);
  // Writing the address does not open it either.
  await ana.goto("/desarrollo/empresas");
  await ana.locator(".bar").getByText("Salud Norte").waitFor();
  expect(await ana.getByText("Crear empresa").count()).toBe(0);

  await page.reload();
  await page.getByRole("button", { name: "Ana Ruiz" }).click();
  await panel.getByRole("button", { name: /recuperar la cuenta/ }).click();
  await panel.locator(".secret").waitFor();
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await shot(page, "dev-company");

  await page.getByRole("button", { name: "Pausar empresa" }).click();
  await panel.getByRole("button", { name: "Pausar empresa" }).click();
  await page.getByText("En pausa desde el").waitFor();
  await shot(page, "dev-paused");
  await ana.reload();
  await ana.getByText("Por ahora nadie puede entrar a Salud Norte").waitFor();
  await shot(ana, "dev-paused-admin");
  await page.getByRole("button", { name: "Reactivar empresa" }).click();
  await page.getByRole("button", { name: "Pausar empresa" }).waitFor();
  await ana.reload();
  await ana.locator(".bar").getByText("Salud Norte").waitFor();

  // Someone who already has an account joins the team at once, and works in both places.
  await page.getByRole("link", { name: "Equipo" }).click();
  await page.getByRole("button", { name: "Agregar persona" }).click();
  await panel.getByLabel("Nombre").fill("Ana Ruiz");
  await panel.getByLabel("Correo").fill("ana@example.test");
  await panel.getByRole("button", { name: "Crear invitación" }).click();
  await page.getByRole("button", { name: "Ana Ruiz" }).waitFor();
  await page.getByRole("button", { name: "Agregar persona" }).click();
  await panel.getByLabel("Nombre").fill("Luz Vega");
  await panel.getByLabel("Correo").fill("luz@example.test");
  await panel.getByRole("button", { name: "Crear invitación" }).click();
  const joining = await panel.locator(".secret").innerText();
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await page.getByText("Invitación enviada").waitFor();
  await shot(page, "dev-team");

  await ana.reload();
  await openAccount(ana);
  await shot(ana, "dev-switch");
  await ana.getByRole("link", { name: "Panel de desarrollo" }).click();
  await ana.getByRole("heading", { name: "Empresas" }).waitFor();
  await ana.getByRole("link", { name: "Salud Norte" }).waitFor();
  await shot(ana, "dev-companies");
  await openAccount(ana);
  await ana.getByRole("link", { name: "Volver a mi organización" }).click();
  await ana.locator(".bar").getByText("Salud Norte").waitFor();

  const { page: luz, problems: ofLuz } = await open(browser, server.url, {
    viewport: { width: 390, height: 800 },
    colorScheme: "dark",
  });
  await luz.goto(joining);
  await luz
    .getByRole("heading", {
      name: "Te damos la bienvenida al equipo de desarrollo",
    })
    .waitFor();
  await luz.getByLabel("Contraseña nueva").fill(PASSWORD);
  await luz.getByRole("button", { name: "Guardar contraseña" }).click();
  await setUpSecondFactor(luz);
  await luz.getByRole("link", { name: "Salud Norte" }).click();
  await luz.getByRole("heading", { name: "Salud Norte" }).waitFor();
  await shot(luz, "dev-phone");

  await page.reload();
  await page.getByRole("button", { name: "Luz Vega" }).click();
  await panel.getByRole("button", { name: "Quitar del equipo" }).click();
  await page.getByText("Ya no está en el equipo").waitFor();
  await luz.goto("/");
  await luz.getByText("Todavía no tienes una organización").waitFor();
  await luz.getByRole("button", { name: "Salir" }).click();
  await luz.getByRole("button", { name: "Entrar" }).waitFor();
  expect([problems, ofAna, ofLuz]).toEqual([[], [], []]);
}, 90_000);
