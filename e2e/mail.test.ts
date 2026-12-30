import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, menu, open, shot, signIn } from "./browser";
import { linkOf, openPost } from "./post";
import { startServer } from "./server";

const post = openPost();
let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  const settings = post.settings("https://aedes.example.test");
  [server, browser] = await Promise.all([
    startServer(settings),
    chromium.launch(),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
  post.close();
});

test("an invitation arrives by email, and a forgotten password changes with another", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const ana = await open(browser, server.url);
  await enterAsAdmin(ana.page, "ana@example.test");
  await menu(ana.page, "Organización").click();
  await ana.page.getByRole("button", { name: "Invitar persona" }).click();
  const panel = ana.page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill("Leo Paz");
  await panel.getByLabel("Correo").fill("leo@example.test");
  await panel.getByRole("radio", { name: "Administración" }).check();
  await panel.getByRole("button", { name: "Crear invitación" }).click();
  await panel.getByText("Ya le enviamos el enlace por correo.").waitFor();
  await shot(ana.page, "mail1-invited");
  expect(ana.problems).toEqual([]);

  const leo = await open(browser, server.url, {
    viewport: { width: 360, height: 740 },
  });
  await leo.page.goto(server.url + linkOf(await post.letter(0)));
  await leo.page.getByLabel("Contraseña nueva").fill("una frase de Leo");
  await leo.page.getByRole("button", { name: "Guardar contraseña" }).click();
  await leo.page.getByRole("heading", { name: "Protege tu cuenta" }).waitFor();
  await leo.page.context().clearCookies();
  await leo.page.goto(server.url);

  await leo.page
    .getByRole("button", { name: "¿Olvidaste tu contraseña?" })
    .click();
  await shot(leo.page, "mail2-forgot");
  await leo.page.getByLabel("Correo").fill("leo@example.test");
  await leo.page.getByRole("button", { name: "Enviarme un enlace" }).click();
  await leo.page.getByText("en unos minutos recibirá un enlace").waitFor();
  await shot(leo.page, "mail3-sent");
  await leo.page.goto(server.url + linkOf(await post.letter(1)));
  await leo.page
    .getByRole("heading", { name: "Elige una contraseña nueva" })
    .waitFor();
  await leo.page.getByLabel("Contraseña nueva").fill("otra frase de Leo");
  await leo.page.getByRole("button", { name: "Guardar contraseña" }).click();
  await leo.page.getByRole("heading", { name: "Protege tu cuenta" }).waitFor();
  expect(await post.letter(2)).toContain("avisos@example.test");
  await leo.page.context().clearCookies();
  await leo.page.goto(server.url);
  await signIn(leo.page, "leo@example.test", "otra frase de Leo");
  await leo.page.getByRole("heading", { name: "Protege tu cuenta" }).waitFor();
  expect(leo.problems).toEqual([]);
}, 60_000);
