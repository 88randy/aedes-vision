import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Route } from "playwright";
import { enterAsAdmin, openAccount, open, shot, signIn } from "./browser";
import { startServer } from "./server";
import { totp } from "./totp";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("an admin signs in, protects the account, changes organization and leaves", async () => {
  const north = await server.createAdmin("Centro Norte", "ana@example.test");
  const south = await server.createAdmin("Centro Sur", "luz@example.test");
  await server.db`insert into center (id, organization_id, code, name)
    values (gen_random_uuid(), ${north}, 'N-01', 'Laboratorio Norte')`;
  await server.db`insert into membership (id, organization_id, user_id, role)
    select gen_random_uuid(), ${south}, id, 'lab' from app_user where email = 'ana@example.test'`;

  const { page, problems } = await open(browser, server.url);
  await page.getByRole("heading").waitFor();
  await shot(page, "1-sign-in");
  await signIn(page, "ana@example.test", "incorrecta");
  await page.getByText("El correo o la contraseña no coinciden.").waitFor();
  await signIn(page, "ana@example.test");

  await page.getByRole("heading", { name: "Protege tu cuenta" }).waitFor();
  await page.getByRole("img", { name: "Código para tu app" }).waitFor();
  await shot(page, "2-second-factor");
  const secret = await page.locator(".secret").innerText();
  await page
    .getByLabel("Código de 6 dígitos de tu app")
    .fill(await totp(secret));
  await page.getByRole("button", { name: "Confirmar código" }).click();

  await page
    .getByRole("heading", { name: "¿En cuál organización vas a trabajar?" })
    .waitFor();
  await shot(page, "3-organization");
  await page.getByRole("button", { name: "Centro Norte" }).click();
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("link", { name: "Centros" }).click();
  await page.getByText("Laboratorio Norte").waitFor();

  await page.reload();
  await page.getByText("Laboratorio Norte").waitFor();

  // Choosing a section before the first page is ready also changes the address.
  const lab = page.getByRole("link", { name: "Laboratorio" });
  const early = async (route: Route) => {
    await lab.click();
    await route.continue();
  };
  await page.route("**/api/centers", early, { times: 1 });
  await page.goto("/");
  await page.getByRole("heading", { name: "Laboratorio" }).waitFor();
  expect(new URL(page.url()).pathname).toBe("/laboratorio");

  // Going anywhere by typing, without the mouse.
  await page.keyboard.press("Control+k");
  const search = page.getByRole("combobox", { name: "Buscar una pantalla" });
  await search.fill("codigos");
  await page.getByRole("option", { name: "Códigos QR" }).waitFor();
  await search.fill("ana");
  await page.getByRole("option", { name: "ana@example.test" }).waitFor();
  await search.fill("b-000777");
  await page.getByRole("option", { name: "Historial de B-000777" }).waitFor();
  await shot(page, "p1-palette");
  await page.keyboard.press("Enter");
  await page.waitForURL("**/historial/B-000777");
  await page.getByText("No hay visitas con ese código.").waitFor();
  await shot(page, "p2-nothing");

  await openAccount(page);
  await shot(page, "p3-account");
  await page.getByRole("button", { name: "Cambiar organización" }).click();
  await page.getByRole("button", { name: "Centro Sur" }).click();
  await page.getByRole("heading", { name: "Laboratorio" }).waitFor();
  expect(await page.getByText("Laboratorio Norte").count()).toBe(0);

  await openAccount(page);
  await page.getByRole("button", { name: "Salir" }).click();
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  await page.reload();
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  expect(problems).toEqual([]);
}, 40_000);

test("leaving works after the session ended by itself", async () => {
  await server.createAdmin("Centro Este", "eva@example.test");
  const { page } = await open(browser, server.url);
  await enterAsAdmin(page, "eva@example.test");
  await openAccount(page);
  await page.context().clearCookies();
  await page.getByRole("button", { name: "Salir" }).click();
  await page.getByRole("button", { name: "Entrar" }).waitFor();
}, 30_000);

test("signing in works with the keyboard, on a phone and in the dark", async () => {
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 360, height: 740 },
    colorScheme: "dark",
  });
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  await shot(page, "5-phone-dark");
  await page.keyboard.press("Tab");
  await page.keyboard.type("nadie@example.test");
  await page.keyboard.press("Tab");
  await page.keyboard.type("incorrecta");
  await page.keyboard.press("Enter");
  await page.getByText("El correo o la contraseña no coinciden.").waitFor();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  expect(problems).toEqual([]);
}, 20_000);

test("Until there is a center, every page that needs one says how to start", async () => {
  await server.createAdmin("Centro Vacío", "vacio@example.test");
  const { page } = await open(browser, server.url);
  await enterAsAdmin(page, "vacio@example.test");
  await page.getByText("Primeros pasos").waitFor();
  for (const path of [
    "/laboratorio",
    "/visitas",
    "/motos",
    "/puntos",
    "/mapa",
    "/existencias",
  ]) {
    await page.goto(path);
    await page.getByText("Para empezar, agrega un centro.").waitFor();
  }
  await page.getByRole("link", { name: "Ir a Centros" }).click();
  await page.getByRole("button", { name: "Agregar centro" }).waitFor();
}, 60_000);
