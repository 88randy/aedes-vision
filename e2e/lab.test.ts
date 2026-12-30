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

type Place = [number, number];

const EGGS: [Place, Place, Place] = [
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
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 1440, height: 900 },
  });
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Laboratorio" }).click();
  await page
    .getByRole("button", { name: "Por llegar al laboratorio: 2" })
    .waitFor();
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
  const file = page.getByLabel("Elegir archivo");
  await file.setInputFiles({ ...photo, buffer: Buffer.from("no") });
  await page.getByText("No se pudo leer la foto.").waitFor();
  await shot(page, "c0-upload");
  await file.setInputFiles(photo);

  // The first time, a short guide. It does not come back by itself.
  const ask = page.getByRole("dialog");
  await ask.getByText("Reconoce los huevos").waitFor();
  await shot(page, "c1-guide");
  await ask.getByRole("button", { name: "Siguiente" }).click();
  await ask.getByText("Cajas o puntos").waitFor();
  await ask.getByRole("button", { name: "Omitir" }).click();

  const desk = page.getByRole("application", { name: "Foto de la papeleta" });
  const total = page.locator(".sum");
  const has = (text: string) => page.getByText(text, { exact: true }).waitFor();
  /** Where a pixel of the photo is while the whole photo is on screen. */
  const at = async ([x, y]: Place) => {
    const box = await desk.boundingBox();
    if (!box) throw new Error("no photo");
    const scale = Math.min(box.width / 1200, box.height / 600);
    return [
      box.x + (box.width - 1200 * scale) / 2 + x * scale,
      box.y + (box.height - 600 * scale) / 2 + y * scale,
    ] as const;
  };
  const click = async (place: Place, options = {}) =>
    page.mouse.click(...(await at(place)), options);
  const drag = async (from: Place, to: Place, options = {}) => {
    await page.mouse.move(...(await at(from)));
    await page.mouse.down(options);
    await page.mouse.move(...(await at(to)), { steps: 3 });
    await page.mouse.up(options);
  };
  await page.getByText("Abriendo foto").waitFor({ state: "detached" });

  // One click leaves a box, dragging draws one of any size, and points are for speed.
  await has("Caja · No hay marcas seleccionadas.");
  await click(EGGS[0]);
  await has("Caja · Marca 1 de 1: Caja");
  await drag([620, 310], [660, 350]);
  await page.keyboard.press("d");
  await click(EGGS[2]);
  await has("Punto · Marca 3 de 3: Punto");
  await has("Borrador guardado en este navegador.");
  await shot(page, "c2-marks");

  // The right button removes a mark, or moves the photo when it is dragged.
  await click(EGGS[2], { button: "right" });
  expect(await total.innerText()).toBe("2 huevos");
  await drag([200, 100], [300, 200], { button: "right" });
  expect(await total.innerText()).toBe("2 huevos");
  await page.keyboard.press("r");
  await page.keyboard.press("Control+z");
  expect(await total.innerText()).toBe("3 huevos");
  await page.keyboard.press("Control+Shift+z");
  expect(await total.innerText()).toBe("2 huevos");
  await page.getByRole("button", { name: "Deshacer" }).click();
  expect(await total.innerText()).toBe("3 huevos");

  // While the pointer holds a mark, the keys do not take it away.
  await page.keyboard.press("v");
  await page.mouse.move(...(await at(EGGS[2])));
  await page.mouse.down();
  await page.mouse.move(...(await at([800, 500])), { steps: 3 });
  await page.keyboard.press("Delete");
  await page.keyboard.press("Control+z");
  await page.mouse.up();
  expect(await total.innerText()).toBe("3 huevos");
  await page.keyboard.press("Control+z");
  expect(await total.innerText()).toBe("3 huevos");

  // The chosen box moves, grows from a corner, and leaves with a key.
  await page.keyboard.press("v");
  await click([640, 330]);
  await has("Seleccionar · Marca 2 de 3: Caja");
  await drag([640, 330], [700, 330]);
  await drag([720, 350], [740, 370]);
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("]");
  await has("Seleccionar · Marca 3 de 3: Punto");
  await page.keyboard.press("Delete");
  expect(await total.innerText()).toBe("2 huevos");
  await page.keyboard.press("Control+z");

  // Scanning the next bag too early changes nothing.
  await page.keyboard.press("d");
  await page.keyboard.press("ArrowRight");
  // All at once inside the page, because the speed of the keys is what tells a reader from a person.
  await desk.evaluate((element) => {
    for (const key of [..."B-000002", "Enter"])
      element.dispatchEvent(
        new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
      );
  });
  await page.getByText("antes de escanear otra bolsa").waitFor();
  expect(await total.innerText()).toBe("3 huevos");

  // Closer with the wheel, and back.
  await page.keyboard.press("r");
  const percent = page.locator(".percent");
  const whole = await percent.innerText();
  await page.mouse.move(...(await at(EGGS[0])));
  await page.mouse.wheel(0, -500);
  await Bun.sleep(100);
  expect(await percent.innerText()).not.toBe(whole);
  await shot(page, "c3-near");
  await page.keyboard.press("1");
  await Bun.sleep(100);
  expect(await percent.innerText()).toBe("100%");
  await page.getByRole("button", { name: "Ajustar foto" }).click();
  await Bun.sleep(100);
  expect(await percent.innerText()).toBe(whole);

  // Settings are remembered.
  await page.keyboard.press("s");
  await ask.getByText("Mixto").waitFor();
  await ask.getByRole("button", { name: "Rojo" }).click();
  await ask.getByLabel("Cuadrícula", { exact: true }).check();
  await ask.getByLabel("Tamaño de la cuadrícula").fill("100");
  await shot(page, "c4-settings");
  await page.keyboard.press("Escape");
  await page.getByLabel("Más acciones").click();
  await shot(page, "c5-more");
  const [saved] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Descargar marcas" }).click(),
  ]);
  const downloaded = await Bun.file(await saved.path()).json();
  // The mouse only knows whole pixels of the screen, so a mark can be two away.
  const values = downloaded.flatMap(
    (mark: { x: number; y: number; size?: Place }) => [
      mark.x,
      mark.y,
      ...(mark.size ?? []),
    ],
  );
  const expected = [294, 188, 12, 24, 680, 311, 61, 60, 900, 420];
  expect(values.length).toBe(expected.length);
  for (const [i, value] of expected.entries()) {
    expect(Math.abs(values[i] - value)).toBeLessThanOrEqual(2);
  }

  // Without the mouse.
  await desk.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  expect(await total.innerText()).toBe("4 huevos");
  await page.keyboard.press("Control+z");

  // Going back asks first, and closing the page loses nothing.
  await page.getByRole("button", { name: "Volver" }).click();
  await ask.getByText("quedan como borrador").waitFor();
  await ask.getByRole("button", { name: "Seguir aquí" }).click();
  await page.reload();
  await page.getByRole("button", { name: /B-000001/ }).click();
  await ask.getByText("3 marcas: 2 cajas y 1 punto").waitFor();
  await ask.getByRole("button", { name: "Recuperar marcas" }).click();
  await page.getByRole("button", { name: "Terminar" }).click();
  await ask.getByText("Este será el conteo oficial de la bolsa.").waitFor();
  await shot(page, "c6-summary");
  await ask.getByRole("button", { name: "Guardar conteo y siguiente" }).click();
  await page.getByText("B-000001: 3 huevos guardados.").waitFor();

  await scan("B-000002");
  await file.setInputFiles(photo);
  await page.getByRole("button", { name: "Terminar" }).click();
  await ask.getByRole("button", { name: "Guardar sin huevos" }).click();
  await page.getByText("B-000002: guardada sin huevos.").waitFor();
  await page.getByText("No hay bolsas por contar.").waitFor();

  // A saved count can only be looked at, until someone corrects it with a reason.
  await scan("B-000001");
  await page.getByText("Conteo guardado. Solo lectura.").waitFor();
  await page.getByText("Abriendo foto").waitFor({ state: "detached" });
  await click(EGGS[2], { button: "right" });
  expect(await total.innerText()).toBe("3 huevos");
  await page.getByRole("button", { name: "Corregir conteo" }).click();
  await page.getByText("Abriendo foto").waitFor({ state: "detached" });
  await click(EGGS[2], { button: "right" });
  expect(await total.innerText()).toBe("2 huevos");
  await page.getByRole("button", { name: "Terminar" }).click();
  await ask.getByLabel("Motivo de la corrección").fill("Era una mancha");
  await ask.getByRole("button", { name: "Guardar conteo y siguiente" }).click();
  await page.getByText("B-000001: 2 huevos guardados.").waitFor();
  await scan("B-000001");
  await page.getByText("Se corrigió: Era una mancha").waitFor();
  await shot(page, "c7-history", { fullPage: true });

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
