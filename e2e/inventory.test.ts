import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { SQL } from "bun";
import { type Browser, chromium, type Page } from "playwright";
import { draw, enterAsAdmin, open, shot, menu, print } from "./browser";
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

/** Two centers, and someone who works in the field in the first. */
async function team(db: SQL, organization: string) {
  const id = () => crypto.randomUUID();
  const [north, south, user, rider] = [id(), id(), id(), id()];
  for (const [center, code, name] of [
    [north, "N1", "Centro Norte"],
    [south, "S1", "Centro Sur"],
  ])
    await db`insert into center (id, organization_id, code, name) values (${center}, ${organization}, ${code}, ${name})`;
  await db`insert into app_user (id, email, display_name) values (${user}, ${`${user}@example.test`}, 'Luis Mora')`;
  await db`insert into membership (id, organization_id, user_id, role) values (${rider}, ${organization}, ${user}, 'field')`;
  await db`insert into membership_center (organization_id, membership_id, center_id)
    values (${organization}, ${rider}, ${north})`;
}

/** A date input value, days from now. */
const inDays = (days: number) =>
  new Date(Date.now() + days * 86_400_000).toISOString().slice(0, 10);

async function addSupply(page: Page, name: string, expires = false) {
  await page.getByRole("button", { name: "Agregar insumo" }).first().click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Nombre").fill(name);
  await panel.getByLabel("Avisar con menos de").fill("50");
  if (expires) await panel.getByLabel("Tiene fecha de caducidad").check();
  await panel.getByRole("button", { name: "Agregar insumo" }).click();
  await panel.waitFor({ state: "detached" });
}

async function enter(
  page: Page,
  name: string,
  quantity: number,
  expires?: string,
) {
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Insumo").selectOption({ label: name });
  await panel.getByLabel("Cantidad").fill(`${quantity}`);
  if (expires) await panel.getByLabel("Fecha de caducidad").fill(expires);
  await panel.getByRole("button", { name: "Registrar entrada" }).click();
  await panel.getByText(`Entraron ${quantity} piezas de ${name}`).waitFor();
}

test("supplies arrive, go out with a person and the day adds up", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  await team(server.db, organization);
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 1440, height: 900 },
  });
  await enterAsAdmin(page, "ana@example.test");
  await menu(page, "Inventario").click();
  await page.getByText("Agrega lo que usa el centro").waitFor();
  await shot(page, "i1-empty");
  await page.getByRole("link", { name: "Agregar insumos" }).click();
  await addSupply(page, "Bolsas");
  await addSupply(page, "Larvicida", true);
  await addSupply(page, "Papeletas");
  await shot(page, "i2-supplies");

  // The form opens before the supplies arrive, and still has them.
  await page.route("**/api/inventory/stock*", async (route) => {
    await Bun.sleep(500);
    await route.continue();
  });
  await menu(page, "Existencias").click();
  await page.getByRole("button", { name: "Registrar entrada" }).click();
  await enter(page, "Bolsas", 200);
  await page.unroute("**/api/inventory/stock*");
  await shot(page, "i3-created");
  const again = page.getByRole("button", { name: "Registrar otra entrada" });
  await again.click();
  await enter(page, "Larvicida", 40, inDays(12));
  await again.click();
  await enter(page, "Larvicida", 100, inDays(400));
  await page.getByRole("button", { name: "Cerrar" }).click();
  // Papeletas has nothing. Larvicida has enough, but part of it expires soon.
  await page.getByRole("button", { name: "1 Con poca existencia" }).waitFor();
  await page.getByRole("button", { name: "1 Por vencer" }).waitFor();
  const names = page.locator("tbody tr td:first-child");
  expect(await names.allInnerTexts()).toEqual([
    "Bolsas",
    "Larvicida",
    "Papeletas",
  ]);
  await page.getByRole("button", { name: "En el centro" }).click();
  expect(await names.allInnerTexts()).toEqual([
    "Papeletas",
    "Larvicida",
    "Bolsas",
  ]);
  await shot(page, "i4-stock");
  await page.getByRole("button", { name: "Por lote" }).click();
  expect(await names.allInnerTexts()).toEqual([
    "L-000002",
    "L-000003",
    "L-000001",
  ]);
  await shot(page, "i4-lots");

  // A code reader types and presses Enter, without touching anything else.
  await menu(page, "Entregas").click();
  await page.getByText("Nadie tiene insumos pendientes").waitFor();
  await page.getByRole("link", { name: "Entregar insumos" }).click();
  await page.getByText("Aquí aparecen los lotes").waitFor();
  const scan = async (code: string) => {
    await page.keyboard.type(code);
    await page.keyboard.press("Enter");
  };
  await scan("L-000009");
  await page.getByText("Ese código no tiene existencias").waitFor();
  await scan("L-000001");
  await scan("l-000001");
  const bags = page.getByLabel("Cantidad de Bolsas L-000001");
  expect(await bags.inputValue()).toBe("2");
  await bags.fill("20");
  await page
    .getByLabel("O elígelo de la lista")
    .selectOption({ label: "Larvicida, L-000002 (40 piezas)" });
  await page.getByLabel("Cantidad de Larvicida L-000002").fill("10");
  await page.getByLabel("¿A quién?").selectOption({ label: "Luis Mora" });
  await shot(page, "i5-hand-out");
  await page.getByRole("button", { name: "Entregar: 2 lotes" }).click();
  await page.getByRole("article").getByText("F-000004").waitFor();
  await shot(page, "i6-voucher");
  await page.emulateMedia({ media: "print" });
  await page.getByText("Recibió: Luis Mora").waitFor();
  await shot(page, "i6-voucher-print");
  await page.emulateMedia({ media: "screen" });
  await menu(page, "Entregas").click();
  await page.getByRole("heading", { name: "Por firmar" }).waitFor();
  await shot(page, "s1-to-sign");
  await page.getByRole("link", { name: /Luis Mora F-/ }).click();
  const receives = page.locator(".signers section", { hasText: "Recibió" });
  await receives.getByRole("button", { name: "Firmar" }).click();
  await page.getByRole("heading", { name: "Firma de Luis Mora" }).waitFor();
  await page.getByRole("button", { name: "Guardar firma" }).click();
  await page.getByText("Falta la firma, o es muy corta").waitFor();
  await draw(page);
  await shot(page, "s2-signing");
  await page.getByRole("button", { name: "Guardar firma" }).click();
  await receives.getByRole("img", { name: "Firma" }).waitFor();
  await page.getByText(/en la pantalla de/).waitFor();
  await shot(page, "s3-signed");
  await print(page, "p1-voucher");
  await menu(page, "Entregas").click();
  expect(await page.getByRole("heading", { name: "Por firmar" }).count()).toBe(
    0,
  );
  await page.getByRole("heading", { name: "Luis Mora" }).waitFor();
  await shot(page, "i6-carried");

  await page.getByRole("button", { name: "Cerrar su día" }).click();
  const day = page.getByRole("dialog");
  const bag = day.getByRole("group", { name: "Bolsas" });
  await bag.getByLabel("Usó").fill("15");
  await bag.getByLabel("Regresó").fill("5");
  await bag.getByText("Cuadra").waitFor();
  const larvicide = day.getByRole("group", { name: "Larvicida" });
  await larvicide.getByLabel("Usó").fill("6");
  await larvicide.getByLabel("Perdió").fill("1");
  await larvicide.getByText("Faltan 3 piezas sin explicar").waitFor();
  await day.getByLabel("¿Qué pasó con lo perdido?").fill("Se rompió");
  await shot(page, "i7-closing");
  await day.getByRole("button", { name: "Cerrar día" }).click();
  await page.getByRole("heading", { name: "Cierre del día" }).waitFor();
  await page.getByText("Entregó: Luis Mora").waitFor();
  await menu(page, "Entregas").click();
  await page.getByText("3 piezas").waitFor();

  await menu(page, "Movimientos").click();
  await page.getByText("Motivo: Se rompió").waitFor();
  await shot(page, "i8-movements");
  await page.getByLabel("Tipo").selectOption({ label: "Pérdida" });
  await page.getByText("1 movimiento", { exact: true }).waitFor();
  const [file] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("link", { name: "Descargar para Excel" }).click(),
  ]);
  const text = await Bun.file(await file.path()).text();
  expect(text.trim().split("\n")).toHaveLength(2);
  expect(text).toContain("Pérdida,Larvicida,L-000002,1,Luis Mora,,0,130,");
  await page.getByRole("button", { name: "Deshacer" }).click();
  await page.getByLabel("Motivo").fill("Apareció en la mochila");
  await page.getByRole("button", { name: "Deshacer movimiento" }).click();
  await page.getByText("Deshecho", { exact: true }).waitFor();

  await page.getByRole("link", { name: "L-000002" }).click();
  await page.getByText("Lo lleva, de Centro Norte").waitFor();
  // Above every page: its section, its list and what is open.
  const trail = page.getByRole("navigation", { name: "Dónde estás" });
  expect(await trail.getByRole("listitem").allInnerTexts()).toEqual([
    "",
    "Inventario",
    "Existencias",
    "L-000002",
  ]);
  await trail.getByRole("link", { name: "Existencias" }).click();
  await page.getByRole("heading", { name: "Existencias" }).waitFor();
  await page.goBack();
  await page.getByRole("link", { name: "Larvicida" }).click();
  await page.getByRole("heading", { name: "Kárdex" }).waitFor();
  await page.getByText("+100 piezas").waitFor();
  await shot(page, "i9-supply", { fullPage: true });
  await page.goBack();
  await page.getByText("Lo lleva, de Centro Norte").waitFor();
  await shot(page, "i9-lot", { fullPage: true });
  await page.getByRole("link", { name: "Trasladar" }).click();
  await page.getByLabel("Cantidad de Larvicida L-000002").fill("5");
  await page.getByLabel("¿A dónde?").selectOption("Centro Sur");
  await page.getByRole("button", { name: "Trasladar: 1 lote" }).click();
  await page.getByRole("cell", { name: "Centro Sur" }).first().waitFor();

  // With a second warehouse, people say where things are.
  await menu(page, "Almacenes").click();
  await page.getByRole("button", { name: "Agregar almacén" }).click();
  const place = page.getByRole("dialog");
  await place.getByLabel("Nombre").fill("Cuarto frío");
  await place.getByRole("button", { name: "Agregar almacén" }).click();
  await place.waitFor({ state: "detached" });
  await shot(page, "i15-warehouses");
  await menu(page, "Existencias").click();
  await page.getByRole("link", { name: "Registrar salida" }).click();
  // Who receives stays when the shelf changes.
  await page.getByText("Entregar a una persona").click();
  await page.getByLabel("¿A quién?").selectOption({ label: "Luis Mora" });
  const from = page.getByLabel("¿De qué almacén sale?");
  await from.selectOption({ label: "Cuarto frío" });
  await from.selectOption({ label: "Principal" });
  await page
    .getByLabel("O elígelo de la lista")
    .selectOption({ label: "Larvicida, L-000003 (100 piezas)" });
  await page.getByLabel("Cantidad de Larvicida L-000003").fill("1");
  await page.getByRole("button", { name: "Entregar: 1 lote" }).click();
  await page.waitForURL(/movimientos\/\d/);
  await page.goBack();
  await page.getByText("Trasladar a otro almacén o centro").click();
  await page
    .getByLabel("¿De qué almacén sale?")
    .selectOption({ label: "Principal" });
  await page
    .getByLabel("O elígelo de la lista")
    .selectOption({ label: "Larvicida, L-000003 (99 piezas)" });
  await page.getByLabel("Cantidad de Larvicida L-000003").fill("30");
  await page.getByLabel("¿A dónde?").selectOption({ label: "Cuarto frío" });
  await shot(page, "i16-transfer");
  await page.getByRole("button", { name: "Trasladar: 1 lote" }).click();
  await page.getByText("Centro Norte, Cuarto frío").first().waitFor();
  await shot(page, "i17-transfer-voucher");
  await menu(page, "Existencias").click();
  await page
    .getByLabel("Almacén", { exact: true })
    .selectOption({ label: "Cuarto frío" });
  await page.getByRole("cell", { name: "30 piezas" }).waitFor();
  await shot(page, "i18-one-warehouse");

  await menu(page, "Códigos QR").click();
  await page.getByRole("button", { name: "Uno de cada lote" }).click();
  await page.getByLabel("Códigos de Bolsas L-000001").fill("4");
  await page.keyboard.press("Tab");
  await page.getByText("Hoja con 6 códigos").waitFor();
  await shot(page, "i10-codes", { fullPage: true });
  await print(page, "p2-codes");
  await page.emulateMedia({ media: "screen", colorScheme: "dark" });
  await menu(page, "Existencias").click();
  await page.getByRole("link", { name: "Larvicida" }).waitFor();
  await shot(page, "i12-dark");
  await page.setViewportSize({ width: 390, height: 844 });
  await shot(page, "i13-narrow", { fullPage: true });
  await menu(page, "Movimientos").click();
  await page.getByText("Motivo: Se rompió").first().waitFor();
  await shot(page, "i14-narrow", { fullPage: true });
  const width = await page
    .locator("main.page")
    .evaluate((main) => Math.max(main.scrollWidth, main.clientWidth));
  expect(width).toBeLessThanOrEqual(390);
  expect(problems).toEqual([]);
}, 60_000);

/** What a camera would send while someone holds this picture in front of it. */
function film(rgba: Buffer, width: number, height: number) {
  const size = width * height;
  const luma = Buffer.alloc(size);
  for (let i = 0; i < size; i++) luma[i] = rgba[i * 4] as number;
  const frame = Buffer.concat([
    Buffer.from("FRAME\n"),
    luma,
    Buffer.alloc(size / 2, 128),
  ]);
  return Buffer.concat([
    Buffer.from(`YUV4MPEG2 W${width} H${height} F10:1 Ip A1:1 C420mpeg2\n`),
    ...Array(10).fill(frame),
  ]);
}

test("the camera reads the code that the app draws", async () => {
  const organization = await server.createAdmin("Sur", "eva@example.test");
  await team(server.db, organization);
  const first = await open(browser, server.url);
  await enterAsAdmin(first.page, "eva@example.test");
  await menu(first.page, "Inventario").click();
  await first.page.getByRole("link", { name: "Agregar insumos" }).click();
  await addSupply(first.page, "Bolsas");
  await menu(first.page, "Existencias").click();
  await first.page.getByRole("button", { name: "Registrar entrada" }).click();
  await enter(first.page, "Bolsas", 60);
  const drawn = await first.page
    .getByRole("img", { name: "Código L-000001" })
    .evaluate((qr) => qr.outerHTML);
  const cookies = await first.page.context().cookies();

  // The label on a gray table, a little turned, as a hand would hold it.
  const table = await browser.newPage({
    viewport: { width: 640, height: 480 },
  });
  await table.setContent(
    `<style>body{margin:0;background:#8a8a8a}svg{width:200px;height:200px;padding:20px;box-sizing:content-box;position:absolute;left:200px;top:120px;transform:rotate(8deg);background:#fff}</style>${drawn}`,
  );
  const png = (await table.screenshot()).toString("base64");
  const pixels = await table.evaluate(async (png) => {
    const image = new Image();
    image.src = `data:image/png;base64,${png}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [640, 480];
    const context = canvas.getContext("2d");
    context?.drawImage(image, 0, 0);
    return Array.from(context?.getImageData(0, 0, 640, 480).data ?? []);
  }, png);

  const folder = await mkdtemp(join(tmpdir(), "aedes-camera-"));
  const path = join(folder, "label.y4m");
  await writeFile(path, film(Buffer.from(pixels), 640, 480));
  const camera = await chromium.launch({
    args: [
      "--use-fake-device-for-media-stream",
      "--use-fake-ui-for-media-stream",
      `--use-file-for-fake-video-capture=${path}`,
    ],
  });
  try {
    const context = await camera.newContext({ baseURL: server.url });
    await context.addCookies(cookies);
    // The first camera of some computers never starts, so the next one is used.
    await context.addInitScript(() => {
      const media = navigator.mediaDevices;
      const real = media.getUserMedia.bind(media);
      media.getUserMedia = async (wanted) => {
        if ((wanted?.video as MediaTrackConstraints).facingMode)
          throw new DOMException("busy", "NotReadableError");
        return real(wanted);
      };
    });
    const page = await context.newPage();
    page.setDefaultTimeout(8_000);
    await page.goto("/existencias");
    await page.getByRole("button", { name: "Usar la cámara" }).click();
    await page.getByRole("heading", { name: "Bolsas" }).waitFor();
    expect(new URL(page.url()).pathname).toBe("/existencias/L-000001");

    // When none starts, it says why.
    await page.evaluate(() => {
      navigator.mediaDevices.getUserMedia = async () => {
        throw new DOMException("busy", "NotReadableError");
      };
    });
    await page.getByRole("link", { name: "Existencias" }).first().click();
    await page.getByRole("button", { name: "Usar la cámara" }).click();
    await page.getByText("La cámara no responde.").waitFor();
  } finally {
    await camera.close();
    await rm(folder, { recursive: true });
  }
}, 60_000);
