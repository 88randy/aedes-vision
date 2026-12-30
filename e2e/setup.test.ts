import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import {
  openAccount,
  enterAsAdmin,
  open,
  shot,
  signIn,
  choose,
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

test("an admin prepares a center, invites field staff and plans the week", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await enterAsAdmin(page, "ana@example.test");

  // The empty application says where to start.
  await page.getByRole("link", { name: "Ir a Centros" }).click();
  await page.getByRole("button", { name: "Agregar centro" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill("Laboratorio Norte");
  await panel.getByLabel("Clave").fill("n-01");
  await panel.getByRole("button", { name: "Agregar centro" }).click();
  await page.getByRole("button", { name: "Laboratorio Norte N-01" }).waitFor();

  // A file with mistakes names the rows to fix and saves nothing.
  await page.getByRole("link", { name: "Territorio" }).click();
  await page.getByRole("link", { name: "Puntos" }).click();
  await page.getByRole("button", { name: "Importar puntos" }).click();
  const file = panel.locator("input[type=file]");
  const bad =
    "codigo;nombre;latitud;longitud\nP-1;Casa;19,43;-99,13\nP-1;Otra;norte;-99\n";
  await file.setInputFiles({
    name: "puntos.csv",
    mimeType: "text/csv",
    buffer: Buffer.from(bad),
  });
  await panel.getByText("Fila 3").waitFor();
  await panel.getByText("La latitud no es válida.").waitFor();
  await shot(page, "m2-import-problems");
  await file.setInputFiles(`${import.meta.dir}/points.xlsx`);
  await panel.getByText("Todo está bien: 4 puntos listos.").waitFor();
  await panel.getByRole("button", { name: "Guardar 4 puntos" }).click();
  await page.getByRole("button", { name: "Escuela primaria P-001" }).waitFor();
  await page.getByRole("button", { name: "Parque 104" }).waitFor();
  await shot(page, "m2-points");

  await page.getByRole("button", { name: "Casa azul P-003" }).click();
  await panel.locator("point-map[data-ready]").waitFor();
  await panel.locator("point-map").click({ position: { x: 60, y: 60 } });
  expect(await panel.getByLabel("Latitud").inputValue()).not.toBe("19.436");
  await shot(page, "m2-point");
  await panel.getByRole("button", { name: "Guardar cambios" }).click();
  await panel.waitFor({ state: "detached" });

  // The invited person chooses a password from the link.
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("button", { name: "Invitar persona" }).click();
  await panel.getByLabel("Nombre").fill("Luz Mora");
  await panel.getByLabel("Correo").fill("luz@example.test");
  await shot(page, "m2-invite");
  await panel.getByRole("button", { name: "Crear invitación" }).click();
  await panel.getByRole("button", { name: "Copiar enlace" }).click();
  await panel.getByRole("button", { name: "Enlace copiado" }).waitFor();
  const link = await page.evaluate(() => navigator.clipboard.readText());
  await panel.getByRole("button", { name: "Cerrar" }).click();
  await page.getByText("Invitación enviada").waitFor();
  await shot(page, "m2-people");

  const luz = await open(browser, server.url, {
    viewport: { width: 360, height: 740 },
  });
  await luz.page.goto("about:blank");
  await luz.page.goto(link);
  await luz.page
    .getByRole("heading", { name: "Te damos la bienvenida a Centro Norte" })
    .waitFor();
  await shot(luz.page, "m2-welcome");
  await luz.page.getByLabel("Contraseña nueva").fill(PASSWORD);
  await luz.page.getByRole("button", { name: "Guardar contraseña" }).click();
  await luz.page
    .getByRole("heading", { name: "Tus visitas están en la app del teléfono" })
    .waitFor();
  expect(luz.page.url()).toBe(`${server.url}/`);

  // Planning from the list and from the map.
  await page.getByRole("link", { name: "Visitas" }).click();
  await page.locator("point-map[data-ready]").waitFor();
  await page.getByRole("checkbox", { name: "Mercado" }).check();
  await page.getByRole("checkbox", { name: "Parque" }).check();
  await page.getByText("2 puntos elegidos").waitFor();
  // Without a person nothing is sent, and writing opens the list.
  await page.getByRole("button", { name: "Asignar visitas" }).click();
  await page.keyboard.type("L");
  await page.locator(".picker:popover-open").waitFor();
  await shot(page, "m2-picker");
  await page.keyboard.press("Escape");
  await choose(page, "Persona", "Luz Mora");
  await page.getByLabel("Repetir").selectOption("Cada semana, 2 semanas");
  await shot(page, "m2-visits-selecting");
  await page.getByRole("button", { name: "Asignar visitas" }).click();
  await page
    .getByText(/^Luz Mora, /)
    .nth(1)
    .waitFor();
  expect(
    await page.locator(".row").getByText("Sin visita", { exact: true }).count(),
  ).toBe(2);
  await page.getByRole("button", { name: "Semana siguiente" }).click();
  await page
    .getByText(/^Luz Mora, /)
    .nth(1)
    .waitFor();
  await page
    .getByRole("button", { name: /^Quitar visita de Luz Mora/ })
    .first()
    .click();
  await page
    .locator(".row")
    .getByText("Sin visita", { exact: true })
    .nth(2)
    .waitFor();
  await page.getByLabel("Estado").selectOption({ label: "Sin visita" });
  await page.getByText("3 puntos", { exact: true }).waitFor();
  // A point is a row to choose, not something that looks like a button.
  expect(
    await page
      .getByText("Escuela primaria", { exact: true })
      .evaluate(
        (name) => getComputedStyle(name.parentElement!).backgroundColor,
      ),
  ).toBe("rgba(0, 0, 0, 0)");
  await shot(page, "m2-visits");
  await page.setViewportSize({ width: 375, height: 800 });
  await page.getByRole("checkbox", { name: "Elegir todos" }).check();
  await page.getByText("3 puntos elegidos").waitFor();
  await shot(page, "m2-visits-phone");
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  expect([...problems, ...luz.problems]).toEqual([]);

  // A week that could not be loaded never looks like a week without visits.
  await page.route("**/api/assignments?*", (route) =>
    route.fulfill({ status: 500, json: { code: "internal" } }),
  );
  await page.getByRole("button", { name: "Semana siguiente" }).click();
  await page.getByText("Algo falló en el servidor").waitFor();
  expect(
    await page.locator(".row").getByText("Sin visita", { exact: true }).count(),
  ).toBe(0);
}, 60_000);

test("someone with an account signs in to accept, and a used link says so", async () => {
  await server.createAdmin("Centro Sur", "leo@example.test");
  await server.createAdmin("Centro Este", "eva@example.test");
  const { page } = await open(browser, server.url);
  await enterAsAdmin(page, "leo@example.test");
  await page.getByRole("link", { name: "Organización" }).click();
  await page.getByRole("button", { name: "Invitar persona" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill("Eva");
  await panel.getByLabel("Correo").fill("eva@example.test");
  await panel.getByRole("radio", { name: "Administración" }).check();
  await panel.getByRole("button", { name: "Crear invitación" }).click();
  const link = await panel.locator(".secret").innerText();

  const eva = await browser.newPage({ locale: "es-MX" });
  await eva.goto(link);
  await eva
    .getByRole("heading", { name: "Entra para unirte a Centro Sur" })
    .waitFor();
  await enterAsAdmin(eva, "eva@example.test");
  await eva.getByRole("button", { name: "Unirme" }).click();
  await eva.getByText("Centro Sur").waitFor();
  await openAccount(eva);
  await eva.getByRole("button", { name: "Cambiar organización" }).waitFor();

  const again = await browser.newPage({ locale: "es-MX" });
  await again.goto(link);
  await again
    .getByRole("heading", { name: "Este enlace ya se usó o venció" })
    .waitFor();
  await again.getByRole("button", { name: "Ir al inicio" }).click();
  await signIn(again, "eva@example.test");
  await again.getByRole("heading", { name: "Escribe tu código" }).waitFor();
}, 40_000);
