// The same screens in English, on the web and on the phone.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Page } from "playwright";
import { api, open, openAccount, shot } from "./browser";
import { startPhone } from "./phone";
import { PASSWORD, startServer } from "./server";
import { totp } from "./totp";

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

const SPANISH =
  /[¿¡ñ]|\b(de|del|la|el|los|las|para|con|sin|por|una|hoy|puntos?|semana|agregar|guardar|cerrar|buscar)\b/i;

/** What is read or announced, without the names people wrote. */
async function spanishOn(page: Page) {
  const texts = await page.evaluate(() => [
    ...document.body.innerText.split("\n"),
    ...[...document.querySelectorAll("[aria-label], [placeholder]")].flatMap(
      (element) => [
        element.getAttribute("aria-label") ?? "",
        element.getAttribute("placeholder") ?? "",
      ],
    ),
  ]);
  // Places keep their names.
  return texts.filter(
    (text) =>
      SPANISH.test(text) && !/^(Español|El Salvador|.*, UTC.*)$/.test(text),
  );
}

test("everything is in the language of the person", async () => {
  await server.createAdmin("North Program", "ana@example.test");
  const { page, problems } = await open(browser, server.url, {
    locale: "en-US",
  });

  // Nobody is known yet, so the browser decides, and it can be changed.
  await page.getByLabel("Email").waitFor();
  await page.getByLabel("Language").selectOption("es");
  await page.getByLabel("Correo").waitFor();
  await page.getByLabel("Idioma").selectOption("en");
  await page.getByLabel("Email").fill("ana@example.test");
  await shot(page, "english-sign-in");
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByText("Protect your account").waitFor();
  await page
    .getByLabel("6-digit code from your app")
    .fill(
      await totp(await page.locator(".secret", { hasText: /\w/ }).innerText()),
    );
  await page.getByRole("button", { name: "Confirm code" }).click();
  await page.getByRole("link", { name: "Go to Centers" }).waitFor();

  const center = await api<{ id: string }>(page, "/centers", {
    code: "N1",
    name: "North",
  });
  for (const [code, name, latitude, longitude] of [
    ["P-001", "Elementary school", "19.4326", "-99.1332"],
    ["P-002", "Market", "19.429", "-99.14"],
  ])
    await api(page, "/points", {
      center_id: center.id,
      code,
      name,
      latitude,
      longitude,
    });

  // Every page of the menu, one by one.
  await page.reload();
  await page.getByRole("navigation").first().waitFor();
  const places = [
    "asignacion visitas centros personas telefonos puntos cuadrantes cuadrantes/importar mapa",
    "liberaciones plan-liberaciones capsulas incidencias motos gasolina",
    "existencias existencias/registrar/entrada existencias/registrar/salida movimientos insumos entregas almacenes codigos",
    "laboratorio muestras etiquetas ovitrampas papeletas historial resultados wolbachia",
    "clima reporte revisar recorridos organizacion ajustes cuenta",
  ].flatMap((line) => line.split(" "));
  const left: string[] = [];
  for (const place of places) {
    // Loading everything again for each one would be slow.
    await page.evaluate((path) => {
      history.pushState(null, "", path);
      dispatchEvent(new PopStateEvent("popstate"));
    }, `/${place}`);
    await page.locator("main > *").first().waitFor({ state: "attached" });
    await page.waitForLoadState("networkidle");
    await shot(page, `english-${place.replaceAll("/", "-")}`);
    for (const text of await spanishOn(page)) left.push(`${place}: ${text}`);
  }
  expect(left).toEqual([]);

  // What the address says does not depend on the language.
  const ring = [
    [-99.18, 19.428],
    [-99.174, 19.428],
    [-99.174, 19.438],
    [-99.18, 19.438],
    [-99.18, 19.428],
  ];
  await api(page, "/territory/save", {
    items: [
      {
        id: crypto.randomUUID(),
        center_id: center.id,
        kind: "quadrant",
        code: "C-01",
        place: { area: [ring] },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });
  await page.goto("/cuadrantes");
  await page.getByRole("button", { name: "C-01" }).click();
  await page.getByRole("link", { name: "See on the map" }).click();
  await page.locator(".measures").waitFor();

  // The person chooses, over the organization.
  await openAccount(page);
  await page.getByLabel("Language").selectOption("");
  await page.locator("button.account").waitFor();
  await openAccount(page);
  await page.getByLabel("Idioma").selectOption("en");
  await page.locator("button.account").waitFor();
  await openAccount(page);
  await page.getByLabel("Language").waitFor();

  // The files are in the same language.
  const today = new Date().toISOString().slice(0, 10);
  const file = await page.request.get(
    `/api/results.csv?center_id=${center.id}&from=${today}&to=${today}&language=en`,
  );
  expect(await file.text()).toContain("Week,Year,Date,Code,Point");

  // The phone speaks the language it is set to.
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
  const people = await page.request.get("/api/devices/people");
  const [person] = (await people.json()) as { id: string }[];
  const { code } = await api<{ code: string }>(page, "/devices", {
    person_id: person?.id,
    name: "Phone 1",
    location_mode: "visits",
  });
  const field = await open(browser, phone.url, {
    locale: "en-US",
    viewport: { width: 360, height: 740 },
    geolocation: { latitude: 19.4326, longitude: -99.1332, accuracy: 6 },
    permissions: ["geolocation"],
  });
  field.page.once("dialog", (dialog) =>
    dialog.accept(`aedes:1:${server.url}#${code}`),
  );
  await field.page.getByRole("button", { name: "Scan code" }).click();
  await field.page.getByRole("button", { name: "Start workday" }).click();
  await field.page.getByRole("button", { name: "End workday" }).waitFor();
  await shot(field.page, "english-phone");
  expect(await spanishOn(field.page)).toEqual([]);
  await field.page.getByRole("button", { name: "Report a problem" }).click();
  await field.page.getByRole("button", { name: "Save report" }).waitFor();
  expect(await spanishOn(field.page)).toEqual([]);

  expect(problems).toEqual([]);
  expect(field.problems).toEqual([]);
}, 120_000);
