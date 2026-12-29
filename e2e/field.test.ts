import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot } from "./browser";
import { startPhone } from "./phone";
import { PASSWORD, startServer } from "./server";
import { streets } from "./streets";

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

test("a workday without signal reaches the server once", async () => {
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4326, -99.1332));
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
  const points: string[] = [];
  for (const [code, name, latitude, longitude] of [
    ["P-001", "Escuela primaria", "19.4326", "-99.1332"],
    ["P-002", "Mercado", "19.429", "-99.14"],
    ["P-003", "Casa azul", "19.436", "-99.137"],
    ["P-004", "Parque", "19.431", "-99.131"],
  ]) {
    points.push(
      await api(page, "/points", {
        center_id: center.id,
        code,
        name,
        latitude,
        longitude,
      }),
    );
  }
  const [{ today }] =
    await server.db`select (now() at time zone 'America/Mexico_City')::date::text as today`;
  const [{ id: person }] =
    await server.db`select id from membership where role = 'field'`;
  await api(page, "/assignments", {
    center_id: center.id,
    point_ids: points.slice(0, 3),
    person_id: person,
    due_on: today,
    weeks: 1,
  });

  // Labels to stick on ovitraps and bags.
  await page.goto("/etiquetas");
  await page.getByRole("img", { name: "Código P-001" }).waitFor();
  await page.getByRole("button", { name: "Bolsas", exact: true }).click();
  await page.getByLabel("Cuántas bolsas").fill("6");
  await page.getByRole("button", { name: "Crear etiquetas" }).click();
  await page.getByRole("img", { name: "Código B-000006" }).waitFor();
  await shot(page, "m3-labels");

  // The admin shows a code and the phone reads it.
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("link", { name: "Teléfonos" }).click();
  await page.getByRole("button", { name: "Conectar teléfono" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Quién lo usa").selectOption("Leo Paz");
  await panel.getByLabel("Nombre del teléfono").fill("Moto 1");
  await panel.getByLabel("Todo el recorrido").check();
  await shot(page, "m3-connect");
  const created = page.waitForResponse(
    (r) => r.url().endsWith("/api/devices") && r.request().method() === "POST",
  );
  await panel.getByRole("button", { name: "Crear código" }).click();
  const { code } = (await (await created).json()) as { code: string };
  await panel.getByRole("img", { name: "Código para conectar" }).waitFor();
  await shot(page, "m3-code");

  const field = await open(browser, phone.url, {
    viewport: { width: 360, height: 740 },
    geolocation: { latitude: 19.4326, longitude: -99.1332, accuracy: 6 },
    permissions: ["geolocation"],
  });
  const mobile = field.page;
  let camera = "";
  let taps = 0;
  mobile.on("dialog", (dialog) => dialog.accept(camera));
  const tap = async (name: string) => {
    taps++;
    await mobile.getByRole("button", { name, exact: true }).click();
  };
  await mobile.getByRole("heading", { name: "Conecta este" }).waitFor();
  await shot(mobile, "m3-phone-connect");
  camera = "P-001";
  await tap("Escanear código");
  await mobile.getByText("Ese código no conecta teléfonos").waitFor();
  camera = `aedes:1:${server.url}#${code}`;
  await tap("Escanear código");
  await mobile.getByRole("heading", { name: "3 visitas por hacer" }).waitFor();
  // The streets are downloaded at the office.
  await tap("Ver mapa");
  await mobile.locator("point-map[data-ready]").waitFor();
  const offer = mobile.getByRole("button", { name: "Descargar calles" });
  const map = `${server.files}/map.pmtiles`;
  await Bun.write(map, streets(4.65, -74.08));
  await offer.click();
  await mobile.getByText("© OpenStreetMap").waitFor();
  await offer.waitFor({ state: "hidden" });
  // The points are not where those streets are, so there is something newer to bring.
  await tap("Ver lista");
  await tap("Ver mapa");
  await offer.waitFor();
  await Bun.write(map, streets(19.4326, -99.1332));
  await offer.click();
  await offer.waitFor({ state: "hidden" });
  await tap("Ver lista");
  await tap("Ver mapa");
  await mobile.locator("point-map[data-ready]").waitFor();
  await mobile.waitForTimeout(500);
  expect(await offer.count()).toBe(0);
  await tap("Ver lista");
  await panel.getByText("El teléfono ya está conectado.").waitFor();
  await panel.getByRole("button", { name: "Listo" }).click();
  await page.getByText("Última conexión").waitFor();
  await shot(page, "m3-phones");

  // Signal goes away for the whole day.
  await server.pause();
  await tap("Iniciar jornada");
  await mobile.getByText("Se registra tu recorrido").waitFor();
  await tap("Ver mapa");
  await mobile.locator("point-map[data-ready]").waitFor();
  await mobile.getByText("© OpenStreetMap").waitFor();
  await mobile.waitForTimeout(300);
  await shot(mobile, "m6-phone-map");
  await tap("Ver lista");
  await shot(mobile, "m3-phone-home");
  taps = 0;
  camera = "p-001";
  await tap("Escanear ovitrampa");
  await tap("Papeleta recolectada");
  await tap("Sí");
  camera = "P-002";
  await tap("Escanear bolsa");
  await shot(mobile, "m3-phone-visit");
  await tap("Guardar visita");
  await mobile.getByText("Ese código no es de una bolsa.").waitFor();
  await mobile.getByLabel("Bolsa").fill("B-000001");
  await tap("Guardar visita");
  await mobile.getByText("Visita guardada").waitFor();

  // Scanning it again shows what was saved instead of a second visit.
  camera = "P-001";
  await tap("Escanear ovitrampa");
  await mobile.getByText("Con huevos").waitFor();
  await tap("Volver");

  await mobile.getByRole("button", { name: "Mercado P-002" }).click();
  taps = 0;
  await tap("Papeleta recolectada");
  await tap("No");
  camera = "B-000002";
  await tap("Escanear bolsa");
  await tap("Guardar visita");
  expect(taps).toBeLessThanOrEqual(5);
  await mobile.getByText("Visita guardada").waitFor();

  await mobile.getByRole("button", { name: "Casa azul P-003" }).click();
  await tap("Casa cerrada");
  await mobile.goBack();
  await mobile.getByRole("heading", { name: "1 visita por hacer" }).waitFor();
  await mobile.getByRole("button", { name: "Casa azul P-003" }).click();
  await tap("Casa cerrada");
  await tap("Guardar visita");
  await mobile.getByText("Terminaste tus visitas").waitFor();
  await mobile.getByText("4 registros por enviar").waitFor();
  await shot(mobile, "m3-phone-done");

  // The battery runs out before the signal returns.
  await mobile.goto("about:blank");
  await phone.restart();
  await mobile.goto(phone.url);
  await mobile.getByText("4 registros por enviar").waitFor();
  const [{ count: before }] =
    await server.db`select count(*)::int as count from visit`;
  expect(before).toBe(0);
  await server.resume();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });
  await tap("Terminar jornada");
  await mobile.getByText("Visitaste todos tus puntos.").waitFor();
  await tap("Terminar jornada");
  await mobile.getByRole("button", { name: "Iniciar jornada" }).waitFor();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });

  const saved = await server.db`
    select p.code, v.result::text, v.has_eggs, v.bag_code, v.assignment_id is not null as planned,
           round(v.latitude::numeric, 4)::text as latitude, w.ended_at is not null as ended
    from visit v join sampling_point p on p.id = v.point_id join workday w on w.id = v.workday_id order by p.code`;
  const common = { planned: true, latitude: "19.4326", ended: true };
  expect([...saved]).toEqual([
    {
      code: "P-001",
      result: "collected",
      has_eggs: true,
      bag_code: "B-000001",
      ...common,
    },
    {
      code: "P-002",
      result: "collected",
      has_eggs: false,
      bag_code: "B-000002",
      ...common,
    },
    {
      code: "P-003",
      result: "closed",
      has_eggs: null,
      bag_code: null,
      ...common,
    },
  ]);

  await page.getByRole("button", { name: /^Leo Paz/ }).click();
  await panel.getByRole("button", { name: "Desconectar teléfono" }).click();
  await panel.waitFor({ state: "detached" });
  await tap("Iniciar jornada");
  await mobile
    .getByRole("heading", { name: "Conecta este" })
    .waitFor({ timeout: 15_000 });
  await mobile.getByText("Hay 1 registro sin enviar.").waitFor();
  expect([...problems, ...field.problems]).toEqual([]);
}, 90_000);
