// Light, dark or the one of the system, chosen in the account menu and kept in this browser.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Page } from "playwright";
import { api, choose, enterAsAdmin, open, openAccount, shot } from "./browser";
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

/** The colour the page really paints, which is what a person sees. */
function paper(page: Page) {
  return page.evaluate(
    () => getComputedStyle(document.documentElement).backgroundColor,
  );
}

/** How dark that colour is, from 0 to 255. */
function light(colour: string) {
  const [red = 0, green = 0, blue = 0] = [
    ...colour.matchAll(/\d+(\.\d+)?/g),
  ].map((found) => Number(found[0]));
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The menu stays open while choosing, so the change is seen as it happens. */
async function pickTheme(page: Page, name: string) {
  if (!(await page.locator(".account-menu").isVisible()))
    await openAccount(page);
  await page.getByRole("radio", { name }).click();
  await page
    .getByRole("radio", { name })
    .and(page.locator('[aria-checked="true"]'))
    .waitFor();
}

test("a person chooses light, dark or the theme of the system", async () => {
  await server.createAdmin("Programa Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url, {
    colorScheme: "light",
  });
  await enterAsAdmin(page, "ana@example.test");
  await page.locator("button.account").waitFor();

  // The system says light, and nobody has chosen.
  expect(light(await paper(page))).toBeGreaterThan(200);

  await pickTheme(page, "Oscuro");
  const dark = await paper(page);
  expect(light(dark)).toBeLessThan(60);
  await shot(page, "theme-dark");

  // It is still dark after reloading, without showing the light one first.
  await page.reload();
  await page.locator("button.account").waitFor();
  expect(await paper(page)).toBe(dark);
  expect(
    await page.evaluate(() => document.documentElement.dataset.theme),
  ).toBe("dark");

  // Printing stays on paper white.
  await page.emulateMedia({ media: "print" });
  expect(light(await paper(page))).toBeGreaterThan(200);
  await page.emulateMedia({ media: "screen" });

  // A map that is already open paints itself again, without reloading.
  await api(page, "/centers", { code: "N1", name: "Norte" });
  await page.goto("/mapa");
  const drawn = page.locator("[data-painted]").first();
  await drawn.waitFor({ state: "attached" });
  expect(await drawn.getAttribute("data-painted")).toBe("dark");
  await pickTheme(page, "Claro");
  await page.keyboard.press("Escape");
  expect(await drawn.getAttribute("data-painted")).toBe("light");
  await pickTheme(page, "Oscuro");
  await page.keyboard.press("Escape");
  expect(await drawn.getAttribute("data-painted")).toBe("dark");

  // Light, against a system that says dark.
  await page.emulateMedia({ colorScheme: "dark" });
  await pickTheme(page, "Claro");
  expect(light(await paper(page))).toBeGreaterThan(200);
  await shot(page, "theme-light");

  // Following the system means changing with it.
  await pickTheme(page, "Sistema");
  expect(light(await paper(page))).toBeLessThan(60);
  await page.emulateMedia({ colorScheme: "light" });
  expect(light(await paper(page))).toBeGreaterThan(200);

  // Nothing is stored once it follows the system again.
  expect(await page.evaluate(() => localStorage.getItem("theme"))).toBeNull();

  // The language is in the same menu, one click away.
  if (!(await page.locator(".account-menu").isVisible()))
    await openAccount(page);
  await page.getByLabel("Idioma").selectOption("en");
  await page.locator("button.account").waitFor();
  await pickTheme(page, "Dark");
  expect(light(await paper(page))).toBeLessThan(60);

  expect(problems).toEqual([]);
}, 120_000);

test("the phone has the same two choices, inside Help", async () => {
  await server.createAdmin("Centro Sur", "bea@example.test");
  const { page } = await open(browser, server.url);
  await enterAsAdmin(page, "bea@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "S1",
    name: "Sur",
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
  await page.goto("/telefonos");
  await page.getByRole("button", { name: "Conectar teléfono" }).click();
  const panel = page.getByRole("dialog");
  await choose(panel, "Quién lo usa", "Leo Paz");
  await panel.getByLabel("Nombre del teléfono").fill("Moto 2");
  const created = page.waitForResponse(
    (r) => r.url().endsWith("/api/devices") && r.request().method() === "POST",
  );
  await panel.getByRole("button", { name: "Crear código" }).click();
  const { code } = (await (await created).json()) as { code: string };

  const { page: mobile, problems } = await open(browser, phone.url, {
    viewport: { width: 360, height: 740 },
    colorScheme: "light",
  });
  mobile.on("dialog", (dialog) =>
    dialog.accept(`aedes:1:${server.url}#${code}`),
  );
  await mobile.getByRole("button", { name: "Escanear código" }).click();
  await mobile.getByRole("button", { name: "Ayuda", exact: true }).click();
  await mobile.getByRole("heading", { name: "Ayuda", level: 1 }).waitFor();
  expect(light(await paper(mobile))).toBeGreaterThan(200);
  await shot(mobile, "theme-phone-light");

  await mobile.getByRole("radio", { name: "Oscuro" }).click();
  expect(light(await paper(mobile))).toBeLessThan(60);
  await shot(mobile, "theme-phone");
  // It comes back dark, on the screen where the day starts.
  await mobile.reload();
  await mobile.getByRole("button", { name: "Ayuda", exact: true }).waitFor();
  expect(light(await paper(mobile))).toBeLessThan(60);

  expect(problems).toEqual([]);
}, 120_000);
