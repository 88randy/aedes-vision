import { afterAll, beforeAll, expect, test } from "bun:test";
import { chromium, type Browser, type Page } from "playwright";
import { PASSWORD, startServer } from "./server";
import { totp } from "./totp";

const SHOTS = process.env.SCREENSHOTS;
let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

async function open(options: Parameters<Browser["newPage"]>[0] = {}) {
  const page = await browser.newPage({ baseURL: server.url, ...options });
  page.setDefaultTimeout(8_000);
  const problems: string[] = [];
  page.on("console", (message) => {
    // Browsers log expected 401 answers as errors.
    if (message.type() === "error" && !message.text().includes("status of 4"))
      problems.push(message.text());
  });
  page.on("pageerror", (error) => problems.push(error.message));
  await page.goto("/");
  return { page, problems };
}

async function shot(page: Page, name: string) {
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/${name}.png` });
}

async function signIn(page: Page, email: string, password = PASSWORD) {
  await page.getByLabel("Correo").fill(email);
  await page.getByLabel("Contraseña").fill(password);
  await page.getByRole("button", { name: "Entrar" }).click();
}

test("an admin signs in, protects the account, changes organization and leaves", async () => {
  const north = await server.createAdmin("Centro Norte", "ana@example.test");
  const south = await server.createAdmin("Centro Sur", "luz@example.test");
  await server.db`insert into center (id, organization_id, code, name)
    values (gen_random_uuid(), ${north}, 'N-01', 'Laboratorio Norte')`;
  await server.db`insert into membership (id, organization_id, user_id, role)
    select gen_random_uuid(), ${south}, id, 'lab' from app_user where email = 'ana@example.test'`;

  const { page, problems } = await open();
  await shot(page, "1-sign-in");
  await signIn(page, "ana@example.test", "incorrecta");
  await page.getByText("El correo o la contraseña no coinciden.").waitFor();
  await signIn(page, "ana@example.test");

  await page.getByRole("heading", { name: "Protege tu cuenta" }).waitFor();
  await page.getByRole("img", { name: "Código para tu app" }).waitFor();
  await shot(page, "2-second-factor");
  const secret = await page.locator(".secret").innerText();
  await page
    .getByLabel("Código de 6 dígitos de tu app")
    .fill(await totp(secret));
  await page.getByRole("button", { name: "Confirmar código" }).click();

  await page
    .getByRole("heading", { name: "¿En cuál organización vas a trabajar?" })
    .waitFor();
  await shot(page, "3-organization");
  await page.getByRole("button", { name: "Centro Norte" }).click();
  await page.getByText("Laboratorio Norte").waitFor();
  await shot(page, "4-home");

  await page.reload();
  await page.getByText("Laboratorio Norte").waitFor();
  await page.getByRole("button", { name: "Cambiar organización" }).click();
  await page.getByRole("button", { name: "Centro Sur" }).click();
  await page.getByText("Todavía no hay centros.").waitFor();
  expect(await page.getByText("Laboratorio Norte").count()).toBe(0);

  await page.getByRole("button", { name: "Salir" }).click();
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  await page.reload();
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  expect(problems).toEqual([]);
}, 40_000);

test("signing in works with the keyboard, on a phone and in the dark", async () => {
  const { page, problems } = await open({
    viewport: { width: 360, height: 740 },
    colorScheme: "dark",
  });
  await page.getByRole("button", { name: "Entrar" }).waitFor();
  await shot(page, "5-phone-dark");
  await page.keyboard.press("Tab");
  await page.keyboard.type("nadie@example.test");
  await page.keyboard.press("Tab");
  await page.keyboard.type("incorrecta");
  await page.keyboard.press("Enter");
  await page.getByText("El correo o la contraseña no coinciden.").waitFor();
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  expect(problems).toEqual([]);
}, 20_000);
