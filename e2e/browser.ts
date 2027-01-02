import { expect } from "bun:test";
import type { Browser, BrowserContextOptions, Locator, Page } from "playwright";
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
    await page.screenshot({
      path: `${SHOTS}/${name}.png`,
      animations: "disabled",
      ...options,
    });
}

export async function signIn(page: Page, email: string, password = PASSWORD) {
  await page.getByLabel("Correo").fill(email);
  await page.getByLabel("Contraseña").fill(password);
  await page.getByRole("button", { name: "Entrar" }).click();
}

/** Signs in and sets up the second factor of a new admin. */
export async function enterAsAdmin(page: Page, email: string) {
  await signIn(page, email);
  await setUpSecondFactor(page);
}

export async function setUpSecondFactor(page: Page) {
  await page.getByRole("img", { name: "Código para tu app" }).waitFor();
  const secret = await page.locator(".secret").innerText();
  await page
    .getByLabel("Código de 6 dígitos de tu app")
    .fill(await totp(secret));
  await page.getByRole("button", { name: "Confirmar código" }).click();
}

/** Closer and closer to where the map opened, until it shows a city and not a country. */
export async function zoomToCity(panel: Locator) {
  await panel.locator("home-map[data-ready]").waitFor();
  const near = panel.getByText("Al guardar se descargan las calles de aquí.");
  for (let tries = 0; tries < 12 && !(await near.isVisible()); tries++) {
    await panel.getByRole("button", { name: "Acercar" }).click();
    await panel.page().waitForTimeout(400);
  }
  await near.waitFor();
}

/** The menu with the name of the person. */
export async function openAccount(page: Page) {
  await page.locator("button.account").click();
  const menu = page.locator(".account-menu");
  await menu.waitFor();
  // It arrives with a short movement.
  await menu.evaluate((m) =>
    Promise.all(m.getAnimations().map((a) => a.finished)),
  );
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
  expect(reply.status(), `${path}: ${await reply.text()}`).toBe(200);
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

/** A link of the menu or of the pages of a section. The trail above them has the same names. */
export const menu = (page: Page, name: string) =>
  page.locator("#sections, .pages").getByRole("link", { name });

/** The page as the printer gets it, with the margins that the browser uses. */
export async function print(page: Page, name: string) {
  const size = page.viewportSize();
  // A sheet is narrower than a screen. What is for small screens stays out of it.
  await page.setViewportSize({ width: 720, height: 960 });
  await page.emulateMedia({ media: "print" });
  const { wide, stacked } = await page.evaluate(() => ({
    wide: document.documentElement.scrollWidth > innerWidth,
    stacked: [...document.querySelectorAll("main table thead")].some(
      (head) => !head.checkVisibility(),
    ),
  }));
  if (process.env.SCREENSHOTS)
    await page.pdf({
      path: `${process.env.SCREENSHOTS}/${name}.pdf`,
      preferCSSPageSize: true,
      format: "Letter",
    });
  await page.emulateMedia({ media: "screen" });
  if (size) await page.setViewportSize(size);
  if (wide || stacked)
    throw new Error(`${name} does not fit on paper: ${wide}, ${stacked}`);
}

/** Chooses in a list that can be searched, by writing part of its name. */
export async function choose(
  within: Page | Locator,
  label: string,
  text: string,
) {
  await picked(within, label).click();
  const list = within.locator(".picker:popover-open");
  await list.getByRole("combobox").fill(text);
  await list.getByRole("option", { name: text }).first().click();
  await list.waitFor({ state: "hidden" });
}

/** The button that says what is chosen. */
export function picked(within: Page | Locator, label: string) {
  const page = "page" in within ? within.page() : within;
  return within
    .locator(".field", {
      has: page.getByText(label, { exact: true }),
    })
    .locator("button.picked");
}

/** Waits for something that the page has no text for. */
export async function until(is: () => Promise<boolean>) {
  for (let tries = 0; tries < 80; tries++) {
    if (await is()) return;
    await Bun.sleep(100);
  }
  throw new Error("It did not happen in 8 seconds");
}
