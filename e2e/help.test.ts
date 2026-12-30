import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, menu, open, shot } from "./browser";
import { startServer } from "./server";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("each page says how it is used, and one page has it all", async () => {
  await server.createAdmin("Salud Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await menu(page, "Organización").click();
  await page.getByRole("button", { name: "¿Cómo se usa?" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByText("Invita a cada persona con su correo").waitFor();
  await shot(page, "help-panel");
  await panel.getByRole("link", { name: "Ver toda la ayuda" }).click();
  await page.getByRole("heading", { name: "Ayuda", level: 1 }).waitFor();
  await panel.waitFor({ state: "detached" });
  await page.getByText("Conteo de huevos", { exact: true }).click();
  await page.getByText("Marca cada huevo y guarda el conteo.").waitFor();
  await shot(page, "help");
  expect(problems).toEqual([]);
}, 60_000);
