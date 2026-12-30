import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot, print } from "./browser";
import { startPhone } from "./phone";
import { PASSWORD, startServer } from "./server";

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

test("an ovitrap and its paddles are followed from the label to the figures", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "N1",
    name: "Norte",
  });
  const { token } = await api<{ token: string }>(page, "/people/invitations", {
    email: "leo@example.test",
    display_name: "Leo Paz",
    role: "field",
    center_ids: [center.id],
  });
  const visitor = await browser.newPage();
  await visitor.goto(server.url);
  await api(visitor, "/links/accept", { token, password: PASSWORD });
  await visitor.close();
  for (const [code, name] of [
    ["P-001", "Escuela primaria"],
    ["P-002", "Mercado"],
    ["P-003", "Casa azul"],
  ]) {
    await api(page, "/points", {
      center_id: center.id,
      code,
      name,
      latitude: "19.4326",
      longitude: "-99.1332",
    });
  }
  const [{ id: person }] =
    await server.db`select id from membership where role = 'field'`;
  const supply = await api<{ id: string }>(page, "/inventory/supplies", {
    name: "Papeletas",
    unit: "piece",
    min_stock: null,
    expires: false,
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
    action: { kind: "hand_out", person_id: person },
    items: [{ lot_id: lot.id, quantity: 20 }],
  });

  await page.goto("/etiquetas");
  await page.getByRole("button", { name: "Ovitrampas", exact: true }).click();
  await page.getByLabel("Cuántas ovitrampas").fill("3");
  await page.getByRole("button", { name: "Crear etiquetas" }).click();
  await page.getByRole("img", { name: "Código T-000003" }).waitFor();
  await page.getByRole("button", { name: "Papeletas", exact: true }).click();
  await page.getByLabel("Cuántas papeletas").fill("3");
  await page.getByRole("button", { name: "Crear etiquetas" }).click();
  await page.getByRole("img", { name: "Código PA-000003" }).waitFor();
  await shot(page, "t1-labels");
  await print(page, "p5-labels");

  const { code } = await api<{ code: string }>(page, "/devices", {
    person_id: person,
    name: "Moto 1",
    location_mode: "visits",
  });
  const field = await open(browser, phone.url, {
    viewport: { width: 360, height: 740 },
    geolocation: { latitude: 19.4326, longitude: -99.1332, accuracy: 6 },
    permissions: ["geolocation"],
  });
  const mobile = field.page;
  let camera = `aedes:1:${server.url}#${code}`;
  mobile.on("dialog", (dialog) => dialog.accept(camera));
  const tap = (name: string) =>
    mobile.getByRole("button", { name, exact: true }).click();
  const scan = async (button: string, code: string) => {
    camera = code;
    await tap(button);
  };
  const saved = async () => {
    await tap("Guardar visita");
    await mobile.getByText("Visita guardada").waitFor();
  };
  await tap("Escanear código");
  await tap("Iniciar jornada");
  await mobile.getByText("Terminar jornada").waitFor();

  // Without signal, the phone already knows what it left.
  await server.pause();
  await scan("Escanear ovitrampa", "P-001");
  await tap("Instalé la ovitrampa");
  await scan("Escanear ovitrampa", "PA-000001");
  await tap("Guardar visita");
  await mobile.getByText("Ese código no es de una ovitrampa.").waitFor();
  await scan("Escanear ovitrampa nueva", "T-000001");
  await scan("Escanear papeleta (opcional)", "PA-000001");
  await mobile.getByText("Insumos usados").click();
  await tap("Más Papeletas");
  await shot(mobile, "t2-phone-install");
  await saved();
  await scan("Escanear ovitrampa", "P-002");
  await tap("Instalé la ovitrampa");
  await scan("Escanear ovitrampa", "T-000002");
  // The same as last time, without asking again.
  await mobile.getByText("Papeletas: 1").waitFor();
  await saved();
  await server.resume();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });

  // A week goes by.
  await server.db`update visit set happened_at = happened_at - interval '7 days', device_time = device_time - interval '7 days'`;
  await mobile.goto("about:blank");
  await phone.restart();
  await mobile.clock.install({ time: Date.now() + 86_400_000 });
  await mobile.goto(phone.url);
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });
  await scan("Escanear ovitrampa", "T-000001");
  await mobile.getByText("Ovitrampa T-000001").waitFor();
  await shot(mobile, "t3-phone-known");
  await tap("Papeleta recolectada");
  await tap("Sí");
  await scan("Escanear bolsa", "B-000001");
  await scan("Escanear papeleta (opcional)", "PA-000002");
  await shot(mobile, "t4-phone-collect");
  await saved();
  await scan("Escanear ovitrampa", "T-000002");
  await tap("No encontré la ovitrampa");
  await tap("Sí");
  await scan("Escanear ovitrampa", "T-000003");
  await saved();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });

  await page.goto("/ovitrampas");
  await page.getByRole("link", { name: "T-000003" }).waitFor();
  await page.getByRole("button", { name: /Fuera de uso/ }).click();
  await page.locator(".badge", { hasText: "Perdida" }).waitFor();
  await page.getByRole("button", { name: /sin ovitrampa registrada/ }).click();
  await shot(page, "t5-empty");
  await page.getByRole("button", { name: "Registrar ovitrampa" }).click();
  await page.getByLabel("Código de la ovitrampa").fill("OVI-9");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Registrar ovitrampa" })
    .click();
  await page.getByText("Todos los puntos tienen su ovitrampa").waitFor();
  await page.getByRole("button", { name: /En su punto/ }).click();
  await shot(page, "t6-traps");

  await page.getByRole("link", { name: "Papeletas" }).click();
  await page.getByRole("link", { name: "PA-000002" }).waitFor();
  await shot(page, "t7-paddles");
  const row = page.getByRole("row", { name: /PA-000001/ });
  expect(await row.innerText()).toContain("B-000001");

  await page.getByLabel("Estado").selectOption("En campo");
  await row.waitFor({ state: "detached" });
  await page.getByRole("link", { name: "PA-000002" }).waitFor();

  await page.goto("/historial/P-001");
  await page.getByText("Ovitrampas de este punto").waitFor();
  await page.getByText("Papeleta recogida").waitFor();
  await page.getByText("7 días").first().waitFor();
  await shot(page, "t8-point");

  // What the visits used is already written when the day closes.
  await page.goto("/entregas");
  await page.getByRole("button", { name: "Cerrar su día" }).click();
  await page.getByText("Sus visitas registraron 3 piezas").waitFor();
  expect(await page.getByLabel("Usó").inputValue()).toBe("3");
  await shot(page, "t9-close");
  expect([...problems, ...field.problems]).toEqual([]);
}, 90_000);
