import { expect } from "bun:test";
import type { Browser, BrowserContextOptions, Page } from "playwright";
import { PASSWORD } from "./server";
import { totp } from "./totp";

const SHOTS = process.env.SCREENSHOTS;

export async function open(
  browser: Browser,
  url: string,
  options: BrowserContextOptions = {},
) {
  const page = await browser.newPage({
    baseURL: url,
    timezoneId: "America/Mexico_City",
    ...options,
  });
  page.setDefaultTimeout(8_000);
  const problems: string[] = [];
  const report = (text: string) => {
    problems.push(text);
    // Visible at once, because a broken page usually ends in a timeout.
    console.error(text);
  };
  page.on("console", (message) => {
    // Browsers log expected 401 answers as errors.
    if (message.type() === "error" && !message.text().includes("status of 4"))
      report(message.text());
  });
  page.on("pageerror", (error) => report(error.message));
  await page.goto("/");
  return { page, problems };
}

export async function shot(
  page: Page,
  name: string,
  options: { fullPage?: boolean } = {},
) {
  if (SHOTS)
    await page.screenshot({ path: `${SHOTS}/${name}.png`, ...options });
}

export async function signIn(page: Page, email: string, password = PASSWORD) {
  await page.getByLabel("Correo").fill(email);
  await page.getByLabel("Contraseña").fill(password);
  await page.getByRole("button", { name: "Entrar" }).click();
}

/** Signs in and sets up the second factor of a new admin. */
export async function enterAsAdmin(page: Page, email: string) {
  await signIn(page, email);
  await page.getByRole("img", { name: "Código para tu app" }).waitFor();
  const secret = await page.locator(".secret").innerText();
  await page
    .getByLabel("Código de 6 dígitos de tu app")
    .fill(await totp(secret));
  await page.getByRole("button", { name: "Confirmar código" }).click();
}

/** Calls the API with the session of a page that is already open. */
export async function api<T>(
  page: Page,
  path: string,
  body: object,
): Promise<T> {
  const url = `${new URL(page.url()).origin}/api${path}`;
  const reply = await page.request.post(url, {
    data: body,
    headers: { "x-aedes": "1" },
  });
  expect(reply.status(), path).toBe(200);
  return reply.json();
}
