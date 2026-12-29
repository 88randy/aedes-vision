import { expect } from "bun:test";
import type { Browser, BrowserContextOptions, Page } from "playwright";
import { PASSWORD } from "./server";
import { totp } from "./totp";

const SHOTS = process.env.SCREENSHOTS;
const told = new WeakSet<Browser>();

/** What each page showed at the end, which is what explains a failure on a machine that nobody sees. */
function tellTheEnd(browser: Browser) {
  if (!process.env.CI || told.has(browser)) return;
  told.add(browser);
  const close = browser.close.bind(browser);
  browser.close = async (options) => {
    for (const page of browser.contexts().flatMap((c) => c.pages())) {
      const text = page.evaluate(
        () =>
          `${document.readyState} ${document.querySelectorAll("dialog[open]").length} open, ${document.body.innerText.replaceAll(/\s+/g, " ").slice(0, 600)}`,
      );
      const limit = Bun.sleep(3000).then(() => "does not answer");
      const shown = await Promise.race([text, limit]).catch(String);
      console.log(`at the end, ${page.url()}: ${shown}`);
    }
    await close(options);
  };
}

export async function open(
  browser: Browser,
  url: string,
  options: BrowserContextOptions = {},
) {
  tellTheEnd(browser);
  const page = await browser.newPage({
    baseURL: url,
    locale: "es-MX",
    timezoneId: "America/Mexico_City",
    ...options,
  });
  page.setDefaultTimeout(8_000);
  page.on("framenavigated", (f) => console.log(`trace ${Date.now() % 100000} navigated ${f.url()}`));
  page.on("dialog", (d) => console.log(`trace ${Date.now() % 100000} dialog ${d.type()}`));
  page.on("console", (m) => {
    if (m.text().startsWith("trace")) console.log(m.text());
  });
  await page.addInitScript(() => {
    const say = (what: string) => console.log(`trace ${Date.now() % 100000} ${location.pathname} ${history.length} ${what}`);
    for (const kind of ["popstate", "beforeunload", "pagehide", "pageshow", "click", "close", "cancel"])
      addEventListener(kind, (e) => say(`${kind} ${(e.target as HTMLElement)?.textContent?.slice(0, 40) ?? ""} trusted ${e.isTrusted}`), true);
    for (const name of ["pushState", "replaceState", "back", "go"] as const) {
      const old = history[name] as (...a: unknown[]) => void;
      (history as unknown as Record<string, unknown>)[name] = function (...a: unknown[]) {
        say(`${name} ${a[2] ?? ""}`);
        return old.apply(history, a);
      };
    }
  });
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

/** Draws a signature in the box, like a finger would. */
export async function draw(page: Page) {
  const box = await page.getByRole("img", { name: "Firma aquí" }).boundingBox();
  if (!box) throw new Error("there is nowhere to sign");
  const at = (x: number, y: number) =>
    [box.x + x * box.width, box.y + y * box.height] as const;
  await page.mouse.move(...at(0.15, 0.6));
  await page.mouse.down();
  for (let i = 0; i <= 40; i++) {
    const wave = Math.sin(i * 0.9) * 0.22 * (1 - i / 60);
    await page.mouse.move(...at(0.15 + i * 0.0165, 0.52 - wave));
  }
  await page.mouse.up();
}
