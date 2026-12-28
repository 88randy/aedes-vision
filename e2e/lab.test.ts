import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Page } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
import { collect } from "./seed";
import { startServer } from "./server";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([
    startServer(), // Visible scrollbars take room, as they do on Windows.
    chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"] }),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

const EGGS: [number, number][] = [
  [300, 200],
  [640, 330],
  [900, 420],
];

/** A drawing of a paddle with eggs. */
async function paddle(page: Page) {
  const eggs = EGGS.map(
    ([x, y]) =>
      `<ellipse cx="${x}" cy="${y}" rx="9" ry="3" transform="rotate(${x} ${x} ${y})"/>`,
  );
  await page.setViewportSize({ width: 1200, height: 600 });
  await page.setContent(
    `<style>body{margin:0;background:#b98a56}</style><svg width="1200" height="600">${eggs}</svg>`,
  );
  return page.screenshot();
}

test("a bag goes from the scanner to a corrected count", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  await collect(server.db, organization, [
    { bag: "B-000001", hasEggs: true },
    { bag: "B-000002", hasEggs: false },
  ]);
  const drawing = await browser.newPage();
  const photo = {
    name: "papeleta.png",
    mimeType: "image/png",
    buffer: await paddle(drawing),
  };
  await drawing.close();
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Laboratorio" }).click();
  await page.getByText("Por llegar al laboratorio: 2 bolsas").waitFor();
  await shot(page, "m4-bags");

  // A barcode reader types and presses Enter, without touching anything else.
  const scan = async (code: string) => {
    await page.getByLabel("Escanea la bolsa").waitFor();
    await page.keyboard.type(code);
    await page.keyboard.press("Enter");
  };
  await scan("B-999999");
  await page.getByText("No encontramos esa bolsa.").waitFor();
  await page.getByLabel("Escanea la bolsa").focus();
  await scan("b-000001");
  await page.getByText("En campo: con huevos.").waitFor();
  await page.getByRole("button", { name: "No es esta bolsa" }).click();
  await page.getByText("B-000001 sigue como no recibida.").waitFor();
  await scan("B-000001");
  const file = page.locator("input[type=file]");
  await file.setInputFiles({ ...photo, buffer: Buffer.from("no") });
  await page.getByText("No se pudo leer la foto.").waitFor();
  await file.setInputFiles(photo);

  const frame = page.getByRole("application", { name: "Foto de la papeleta" });
  const marks = frame.locator("circle");
  const [first = [0, 0]] = EGGS;
  const click = async ([x, y]: [number, number]) => {
    const image = await frame.locator("svg").boundingBox();
    if (!image) throw new Error("no photo");
    const scale = image.width / 1200;
    await page.mouse.click(image.x + x * scale, image.y + y * scale);
  };
  await frame.waitFor();
  for (const egg of EGGS) await click(egg);
  await click([500, 100]);
  expect(await marks.count()).toBe(4);
  await click([502, 101]);
  expect(await marks.count()).toBe(3);

  // Undo reverses the last thing done, and two eggs can be side by side.
  const undo = page.getByRole("button", { name: "Deshacer" });
  await undo.click();
  expect(await marks.count()).toBe(4);
  await click([510, 100]);
  expect(await marks.count()).toBe(5);
  await undo.click();
  await undo.click();
  expect(await marks.count()).toBe(3);

  // Scanning the next bag too early changes nothing.
  await frame.focus();
  await page.keyboard.type("B-000002");
  await page.keyboard.press("Enter");
  await page.getByText("antes de escanear otra bolsa").waitFor();
  expect(await marks.count()).toBe(3);

  // Closer, a mark still lands on the same egg.
  await page.getByRole("button", { name: "Acercar" }).click();
  await click(first);
  expect(await marks.count()).toBe(2);
  await click(first);
  await shot(page, "m4-marks");

  // Without the mouse.
  await frame.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  expect(await marks.count()).toBe(4);
  await page.keyboard.press("Control+z");
  expect(await marks.count()).toBe(3);

  // Closing the page loses nothing.
  await page.reload();
  await page.getByRole("button", { name: /B-000001/ }).click();
  await marks.nth(2).waitFor();
  await page.getByText("Recuperamos tus marcas sin guardar.").waitFor();
  await page.getByRole("button", { name: "Guardar conteo" }).click();
  await page.getByText("B-000001: 3 huevos guardados.").waitFor();

  await scan("B-000002");
  await file.setInputFiles(photo);
  await page.getByRole("button", { name: "Guardar sin huevos" }).click();
  await page.getByText("B-000002: guardada sin huevos.").waitFor();
  await page.getByText("No hay bolsas por contar.").waitFor();

  await scan("B-000001");
  await page.getByRole("button", { name: "Corregir conteo" }).click();
  const last = EGGS[2];
  if (last) await click(last);
  expect(await marks.count()).toBe(2);
  await page.getByLabel("Motivo de la corrección").fill("Era una mancha");
  await page.getByRole("button", { name: "Guardar conteo" }).click();
  await page.getByText("B-000001: 2 huevos guardados.").waitFor();
  await scan("B-000001");
  await page.getByText("Se corrigió: Era una mancha").waitFor();
  await shot(page, "m4-history");

  const counts = await server.db`
    select v.bag_code as bag, c.eggs, c.void_reason as reason
    from egg_count c join visit v on v.id = c.visit_id order by c.id`;
  expect([...counts]).toEqual([
    { bag: "B-000001", eggs: 3, reason: "Era una mancha" },
    { bag: "B-000002", eggs: 0, reason: null },
    { bag: "B-000001", eggs: 2, reason: null },
  ]);
  expect(problems).toEqual([]);
}, 60_000);
