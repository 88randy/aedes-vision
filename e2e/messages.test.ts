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

test("a message reaches the phone, and the office sees who read it", async () => {
  await server.createAdmin("Salud Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const {
    mobile,
    tap,
    problems: ofPhone,
  } = await team(browser, page, phone.url);

  await page.goto("/mensajes");
  await page.getByText("Todavía no hay mensajes").waitFor();
  const panel = page.getByRole("dialog");
  const write = async (to: string, text: string) => {
    await menu(page, "Mensajes").click();
    await page.getByRole("button", { name: "Escribir mensaje" }).click();
    await choose(panel, "Para", to);
    await panel.getByLabel("Mensaje").fill(text);
    await shot(page, "messages-write");
    await panel.getByRole("button", { name: "Enviar mensaje" }).click();
    await page.getByRole("heading", { name: `Para: ${to}` }).waitFor();
  };
  await write(
    "Leo Paz",
    "Hoy llueve por la tarde.\nEmpieza por los puntos de la calle Norte.",
  );

  // It arrives by itself, and is read without leaving the first screen.
  await mobile.getByText("Hoy llueve por la tarde.").waitFor({
    timeout: 40_000,
  });
  await shot(mobile, "messages-phone");
  await page.getByText("Recibido, sin leer").waitFor({ timeout: 20_000 });
  await tap("Enterado");
  await mobile.getByText("Hoy llueve por la tarde.").waitFor({
    state: "hidden",
  });
  await page.getByText("Enterado", { exact: true }).waitFor({
    timeout: 20_000,
  });
  await page.getByText("Todos enterados").waitFor();
  await shot(page, "messages-detail");
  // It can be read again.
  await tap("Mensajes");
  await mobile.getByText("Hoy llueve por la tarde.").waitFor();
  expect(await mobile.getByRole("button", { name: "Enterado" }).count()).toBe(
    0,
  );
  await shot(mobile, "messages-phone-all");
  await tap("Volver");

  await write("Todo el personal de campo", "Mañana no hay oficina.");
  await mobile.getByText("Mañana no hay oficina.").waitFor({
    timeout: 70_000,
  });
  await menu(page, "Mensajes").click();
  await page.getByRole("link", { name: "Mañana no hay oficina." }).waitFor();
  await page.getByText("0 de 1 enterados").waitFor();
  await shot(page, "messages-list");
  await page.getByRole("link", { name: "Mañana no hay oficina." }).click();
  await page.getByRole("button", { name: "Retirar mensaje" }).click();
  await shot(page, "messages-void");
  await panel.getByRole("button", { name: "Retirar mensaje" }).click();
  await page.getByText("Ya no aparece en los teléfonos").waitFor();
  await mobile.getByText("Mañana no hay oficina.").waitFor({
    state: "hidden",
    timeout: 70_000,
  });
  await menu(page, "Mensajes").click();
  await page.getByRole("link", { name: /Hoy llueve/ }).waitFor();
  expect(await page.getByText("Mañana no hay oficina.").count()).toBe(0);
  await page.getByLabel("Estado").selectOption({ label: "Retirados" });
  await page.getByRole("link", { name: "Mañana no hay oficina." }).waitFor();
  expect([...problems, ...ofPhone]).toEqual([]);
}, 240_000);
