import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { openAccount, api, enterAsAdmin, open, shot, signIn } from "./browser";
import { PASSWORD, startServer } from "./server";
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

test("a person has a record, and everyone looks after their own account", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Organización" }).waitFor();

  const center = await api<{ id: string }>(page, "/centers", {
    code: "N1",
    name: "Laboratorio Norte",
  });
  const join = async (email: string, display_name: string, role: string) => {
    const { token } = await api<{ token: string }>(
      page,
      "/people/invitations",
      { email, display_name, role, center_ids: [center.id] },
    );
    const visitor = await browser.newPage();
    await visitor.goto(server.url);
    await api(visitor, "/links/accept", { token, password: PASSWORD });
    await visitor.close();
  };
  await join("leo@example.test", "Leo Paz", "field");
  await join("sara@example.test", "Sara Gil", "supervisor");
  const people = await page.request.get(`${server.url}/api/devices/people`);
  const [leo] = (await people.json()) as { id: string }[];
  const supply = await api<{ id: string }>(page, "/inventory/supplies", {
    name: "Bolsas",
    unit: "piece",
    expires: false,
    min_stock: null,
  });
  const lot = await api<{ id: string }>(page, "/inventory/entries", {
    id: crypto.randomUUID(),
    center_id: center.id,
    supply_id: supply.id,
    quantity: 100,
    maker_code: null,
    expires_on: null,
  });
  await api(page, "/inventory/operations", {
    id: crypto.randomUUID(),
    center_id: center.id,
    action: { kind: "hand_out", person_id: leo?.id },
    items: [{ lot_id: lot.id, quantity: 20 }],
  });

  await page.reload();

  // The record opens from the list, and what it names opens too.
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("link", { name: "Leo Paz" }).click();
  await page.getByRole("heading", { name: "Leo Paz" }).waitFor();
  await page.getByText("20 piezas").waitFor();
  await page.getByText("Por firmar").waitFor();
  await shot(page, "n1-record", { fullPage: true });
  await page.getByRole("link", { name: "Entrega de insumos" }).click();
  await page.getByText("Recibió: Leo Paz").waitFor();
  await page.goBack();

  await page.getByRole("button", { name: "Cambiar acceso" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Tiene acceso").uncheck();
  await panel.getByRole("button", { name: "Guardar cambios" }).click();
  await page.getByText("Sin acceso").waitFor();
  await page.getByRole("button", { name: "Cambiar acceso" }).click();
  await panel.getByLabel("Tiene acceso").check();
  await panel.getByLabel("Laboratorio Norte").check();
  await panel.getByRole("button", { name: "Guardar cambios" }).click();
  await page.getByText("Sin acceso").waitFor({ state: "detached" });
  expect(problems).toEqual([]);

  // A supervisor reads it and changes nothing.
  const sara = await open(browser, server.url);
  await signIn(sara.page, "sara@example.test");
  await sara.page.getByRole("link", { name: "Personas" }).click();
  await sara.page.getByRole("link", { name: "Leo Paz" }).waitFor();
  expect(
    await sara.page.getByRole("button", { name: "Invitar persona" }).count(),
  ).toBe(0);
  await sara.page.getByRole("link", { name: "Leo Paz" }).click();
  await sara.page.getByText("20 piezas").waitFor();
  expect(
    await sara.page.getByRole("button", { name: "Cambiar acceso" }).count(),
  ).toBe(0);
  expect(sara.problems).toEqual([]);

  // Leo sees the same on the web, without links to pages for others.
  const own = await open(browser, server.url, {
    viewport: { width: 360, height: 740 },
  });
  await signIn(own.page, "leo@example.test");
  await openAccount(own.page);
  await own.page.getByRole("link", { name: "Mi cuenta" }).click();
  await own.page.getByText("20 piezas").waitFor();
  expect(await own.page.locator("main a").count()).toBe(0);
  await own.page.getByText("1 sesión abierta en otro lugar").waitFor();
  await shot(own.page, "n2-account", { fullPage: true });
  expect(
    await own.page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await own.page.getByRole("button", { name: "Cerrarlas" }).click();
  await own.page.getByText("Tu cuenta solo está abierta aquí").waitFor();

  const form = own.page.getByRole("dialog");
  await own.page.getByRole("button", { name: "Cambiar contraseña" }).click();
  await form.getByLabel("Contraseña actual").fill("no es esta");
  await form.getByLabel("Contraseña nueva").fill("otra frase larga");
  await form.getByRole("button", { name: "Cambiar contraseña" }).click();
  await form.getByText("Esa no es tu contraseña actual.").waitFor();
  await shot(own.page, "n3-password");
  await form.getByLabel("Contraseña actual").fill(PASSWORD);
  await form.getByRole("button", { name: "Cambiar contraseña" }).click();
  await own.page.getByText("Contraseña cambiada").waitFor();

  // The second factor is a choice here, so it can wait.
  await own.page.getByRole("button", { name: "Activar" }).click();
  await own.page.getByRole("button", { name: "Ahora no" }).click();
  await openAccount(own.page);
  await own.page.getByRole("link", { name: "Mi cuenta" }).click();
  await own.page.getByRole("button", { name: "Activar" }).click();
  await own.page.getByRole("img", { name: "Código para tu app" }).waitFor();
  const secret = await own.page.locator(".secret").innerText();
  await own.page
    .getByLabel("Código de 6 dígitos de tu app")
    .fill(await totp(secret));
  await own.page.getByRole("button", { name: "Confirmar código" }).click();
  await openAccount(own.page);
  await own.page.getByRole("link", { name: "Mi cuenta" }).click();
  await own.page.getByText("Activo", { exact: true }).waitFor();
  await openAccount(own.page);
  await own.page.getByRole("button", { name: "Salir" }).click();
  await signIn(own.page, "leo@example.test", "otra frase larga");
  await own.page.getByRole("heading", { name: "Escribe tu código" }).waitFor();
  expect(own.problems).toEqual([]);
}, 60_000);
