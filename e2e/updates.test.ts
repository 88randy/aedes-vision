import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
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

const apk = (name: string) =>
  `${import.meta.dir}/../crates/server/tests/apk/${name}.apk`;

test("a version reaches a phone without getting in the way of the work", async () => {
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

  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "dani@example.test");
  await page.getByRole("link", { name: "Versiones" }).click();
  await page.getByText("Sube el APK que genera").waitFor();
  const panel = page.getByRole("dialog");
  const upload = async (name: string, notes: string, required = false) => {
    await page.getByRole("button", { name: "Subir versión" }).click();
    await panel.getByLabel("Archivo APK").setInputFiles(apk(name));
    await panel.getByLabel("Qué cambió").fill(notes);
    await panel.getByLabel("Obligatoria").setChecked(required);
    await panel.getByRole("button", { name: "Subir versión" }).click();
  };
  await upload("other", "");
  await panel.getByText("Ese APK es de otra app.").waitFor();
  await shot(page, "app-refused");
  await panel.getByRole("button", { name: "Cerrar" }).click();

  await upload("v1", "El mapa abre más rápido.");
  await page.getByRole("heading", { name: "Versión 1.0.0" }).waitFor();
  await page.getByText("Todavía no llega a ninguno").waitFor();
  await page.getByRole("button", { name: "Enviar", exact: true }).click();
  await panel
    .getByLabel("Teléfono", { exact: true })
    .selectOption({ index: 1 });
  await shot(page, "app-send");
  await panel.getByRole("button", { name: "Enviar versión" }).click();
  await page.getByText("Pendiente. Última conexión").waitFor();

  // The phone hears of it by itself. With mobile data the person decides.
  await mobile.getByText("Hay una versión nueva").waitFor({ timeout: 40_000 });
  await mobile.getByText("El mapa abre más rápido.").waitFor();
  await shot(mobile, "app-phone-new");
  await tap("Descargar ahora, 1 MB");
  await mobile.getByText("Hay una versión nueva lista").waitFor();
  await shot(mobile, "app-phone-ready");
  await tap("Actualizar");
  await mobile.getByText("Hay una versión nueva").waitFor({ state: "hidden" });
  await page.reload();
  await page.getByText("Al día", { exact: true }).waitFor();
  await shot(page, "app-version");
  await ana.goto("/telefonos");
  await ana.getByText("Moto 1, versión 1.0.0").waitFor();
  await shot(ana, "app-phones");

  // A required one does not interrupt the workday, and goes before the next.
  await tap("Iniciar jornada");
  await mobile.getByRole("button", { name: "Terminar jornada" }).waitFor();
  await page.getByRole("link", { name: "Versiones" }).click();
  await upload("v2", "Corrige el envío de fotos.", true);
  await page.getByRole("heading", { name: "Versión 1.1.0" }).waitFor();
  await page.getByRole("button", { name: "Enviar", exact: true }).click();
  await panel.getByLabel(/^Todos/).check();
  await panel.getByRole("button", { name: "Enviar versión" }).click();
  await page.getByRole("heading", { name: "Todos los teléfonos" }).waitFor();
  // The phone has it already, and says nothing until the end.
  const isReady = async () => {
    const answer = await fetch(`${phone.url}/call/phone`, {
      method: "POST",
      body: JSON.stringify({ today: new Date().toISOString().slice(0, 10) }),
    });
    const { update } = (await answer.json()) as {
      update: { name: string; is_ready: boolean } | null;
    };
    return update?.name === "1.1.0" && update.is_ready;
  };
  for (let tries = 0; !(await isReady()); tries++) {
    if (tries > 60) throw new Error("the phone did not download it");
    await Bun.sleep(500);
  }
  await mobile.reload();
  await mobile.getByRole("button", { name: "Terminar jornada" }).waitFor();
  expect(await mobile.getByText("Actualiza para empezar").count()).toBe(0);
  await tap("Terminar jornada");
  await tap("Terminar jornada");
  await mobile.getByText("Actualiza para empezar").waitFor({ timeout: 40_000 });
  expect(
    await mobile.getByRole("button", { name: "Iniciar jornada" }).count(),
  ).toBe(0);
  await shot(mobile, "app-phone-required");
  await tap("Actualizar");
  await mobile.getByRole("button", { name: "Iniciar jornada" }).waitFor();

  // Now a new phone can install it.
  await ana.reload();
  await ana.getByRole("button", { name: "Conectar teléfono" }).click();
  await ana.getByLabel("Quién lo usa").selectOption("Leo Paz");
  await ana.getByLabel("Nombre del teléfono").fill("Moto 2");
  await ana.getByRole("button", { name: "Crear código" }).click();
  await ana
    .getByRole("button", { name: "Instalar la aplicación primero" })
    .click();
  await ana.getByRole("img", { name: "Dirección para" }).waitFor();
  await shot(ana, "app-install");

  // News from the phones arrive every 15 seconds, and what is being written stays.
  await page.getByRole("button", { name: "Editar", exact: true }).click();
  const notes = panel.getByLabel(/Qué cambió/);
  await notes.fill("Mapas más rápidos");
  await page.waitForResponse((r) => r.url().includes("/api/developer/apps/"), {
    timeout: 20_000,
  });
  expect(await notes.inputValue()).toBe("Mapas más rápidos");
  await panel.getByRole("button", { name: "Cerrar" }).click();

  await page.getByRole("button", { name: "Detener envío" }).click();
  await panel.getByRole("button", { name: "Detener envío" }).click();
  await page.getByText("Detenida desde el").waitFor();
  await shot(page, "app-stopped");
  await page.getByRole("link", { name: "Versiones" }).click();
  await page.getByRole("link", { name: "1.1.0" }).waitFor();
  await shot(page, "app-versions");
  expect([...problems, ...ofAna, ...ofPhone]).toEqual([]);
}, 120_000);
