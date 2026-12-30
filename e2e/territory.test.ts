import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Page } from "playwright";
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

const SIZE = { width: 1440, height: 900 };

/** An organization with two centers and a point near the place to draw. */
async function enter(name: string, email: string) {
  const organization = await server.createAdmin(name, email);
  for (const [code, center] of [
    ["N1", "Centro Norte"],
    ["N2", "Centro Sur"],
  ])
    await server.db`insert into center (id, organization_id, code, name)
      values (gen_random_uuid(), ${organization}, ${code}, ${center})`;
  await server.db`insert into sampling_point
      (id, organization_id, center_id, code, name, latitude, longitude)
    select gen_random_uuid(), ${organization}, id, v.code, 'Casa', v.latitude, v.longitude
    from center, (values ('A-1', 19.4302, -99.1402), ('A-2', 19.4378, -99.1318))
      as v (code, latitude, longitude)
    where organization_id = ${organization} and center.code = 'N1'`;
  const opened = await open(browser, server.url, { viewport: SIZE });
  await enterAsAdmin(opened.page, email);
  await opened.page.getByRole("link", { name: "Territorio" }).click();
  const map = opened.page.locator("territory-map[data-ready]");
  await map.waitFor();
  const { mouse } = opened.page;
  /** Where a fraction of the map is on the screen now. */
  const place = async ([x, y]: [number, number]) => {
    await map.evaluate((map) => map.scrollIntoView({ block: "end" }));
    const box = await map.boundingBox();
    if (!box) throw new Error("there is no map");
    return [box.x + box.width * x, box.y + box.height * y] as const;
  };
  const at = async (x: number, y: number, options = {}) => {
    await mouse.click(...(await place([x, y])), options);
    // Two clicks that are too close are a double click.
    await Bun.sleep(320);
  };
  const drag = async (from: [number, number], to: [number, number]) => {
    await mouse.move(...(await place(from)));
    await mouse.down();
    await mouse.move(
      ...(await place([(from[0] + to[0]) / 2, (from[1] + to[1]) / 2])),
    );
    await mouse.move(...(await place(to)));
    await mouse.up();
    await Bun.sleep(100);
  };
  return { ...opened, organization, at, drag };
}

const tool = (page: Page, name: string) =>
  page.getByRole("group", { name: "Herramientas" }).getByRole("button", {
    name,
  });

test("an admin draws a quadrant with everything inside and saves it once", async () => {
  const { page, problems, at, drag, organization } = await enter(
    "Norte",
    "ana@example.test",
  );
  const side = page.getByRole("complementary", { name: "Cambios" });
  await shot(page, "t1-empty");

  // Quadrant: corners are counted, one can be taken back, and Enter closes it.
  await page.keyboard.press("p");
  await at(0.2, 0.2);
  await at(0.8, 0.2);
  await at(0.8, 0.8);
  await page.getByText("Esquinas: 3.").waitFor();
  await page.keyboard.press("Control+z");
  await page.getByText("Esquinas: 2.").waitFor();
  await page.keyboard.press("Control+Shift+z");
  await page.getByText("Esquinas: 3.").waitFor();
  await shot(page, "t2-drawing");
  await at(0.2, 0.8);
  await page.keyboard.press("Enter");
  await side.getByText("Cuadrante nuevo").waitFor();
  await page.locator(".measures", { hasText: "Área" }).waitFor();
  await side.getByLabel("Nombre del cuadrante").fill("c-07");
  await side.getByLabel("Centro").waitFor();
  await shot(page, "t3-quadrant");

  // Block: named after its quadrant, and it cannot leave it.
  await tool(page, "Dibujar manzana").click();
  for (const [x, y] of [
    [0.25, 0.25],
    [0.45, 0.25],
    [0.45, 0.6],
    [0.25, 0.6],
  ] as const)
    await at(x, y);
  await at(0.25, 0.6);
  expect(await side.getByLabel("Nombre de la manzana").inputValue()).toBe(
    "C-07-M1",
  );
  // The point stays outside until it is moved.
  await tool(page, "Colocar punto de muestreo").click();
  await at(0.3, 0.3);
  await at(0.6, 0.5);
  await side.getByText("El punto debe quedar dentro de una manzana.").waitFor();
  const save = side.getByRole("button", { name: "Guardar cambios" });
  expect(await save.isDisabled()).toBe(true);
  await shot(page, "t4-problem");
  await tool(page, "Seleccionar y editar").click();
  await at(0.6, 0.5);
  await drag([0.6, 0.5], [0.4, 0.5]);
  await side.getByText("El punto debe quedar").waitFor({ state: "detached" });
  await tool(page, "Colocar punto de liberación").click();
  await at(0.7, 0.3);
  await shot(page, "t5-complete");
  await save.click();
  await page.getByText("5 cambios guardados.").waitFor();
  await side.getByText("Todavía no hay cambios.").waitFor();
  await shot(page, "t6-saved");
  const saved = await server.db`
    select code, kind::text from area_now
    where organization_id = ${organization} order by code`;
  expect([...saved].map(({ code, kind }) => [code, kind])).toEqual([
    ["C-07", "quadrant"],
    ["C-07-M1", "block"],
  ]);

  // Making it smaller asks about the point that stays outside.
  await page.keyboard.press("v");
  await at(0.5, 0.7);
  await side.getByText("Elegido: C-07").waitFor();
  await drag([0.8, 0.2], [0.6, 0.2]);
  await drag([0.8, 0.8], [0.6, 0.8]);
  await side.getByText("Forma cambiada: C-07").waitFor();
  await side.getByLabel("Retirar el punto").click();
  await side.getByLabel("Motivo del cambio").fill("La calle cambió");
  await shot(page, "t7-outside");
  await page.keyboard.press("Control+s");
  await page.getByText("1 cambio guardado.").waitFor();

  // Leaving with something drawn asks first.
  await page.keyboard.press("r");
  await at(0.5, 0.3);
  await page.getByRole("link", { name: "Cuadrantes" }).click();
  const ask = page.getByRole("dialog", { name: "¿Salir sin guardar?" });
  await shot(page, "t8-leave");
  await ask.getByRole("button", { name: "Seguir aquí" }).click();
  await page.goBack();
  await ask.getByRole("button", { name: "Seguir aquí" }).click();
  await side.getByText("Punto de liberación nuevo").waitFor();
  // A link to this same page loses nothing, and the question does not stay open.
  await menu(page, "Mapa").click();
  await ask.getByRole("button", { name: "Salir sin guardar" }).click();
  await ask.waitFor({ state: "detached" });
  await side.getByText("Punto de liberación nuevo").waitFor();
  await page.getByRole("link", { name: "Cuadrantes" }).click();
  await ask.getByRole("button", { name: "Salir sin guardar" }).click();

  // The list tells the same story.
  await page.getByRole("button", { name: "C-07" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByText("La calle cambió").first().waitFor();
  await panel.getByText("Cambió su forma").waitFor();
  await shot(page, "t9-record");
  await panel.getByText("Retirar", { exact: true }).first().click();
  await panel.getByLabel("Motivo").fill("Terminó la campaña");
  await panel.getByRole("button", { name: "Retirar" }).click();
  await page
    .getByRole("button", { name: "C-07" })
    .getByText("Retirado")
    .waitFor();
  expect(problems).toEqual([]);
}, 60_000);

test("proposals, the ruler and corners work without saving anything", async () => {
  const { page, problems, at, drag } = await enter("Sur", "eva@example.test");
  const side = page.getByRole("complementary", { name: "Cambios" });
  await page.keyboard.press("p");
  await at(0.2, 0.2);
  await at(0.7, 0.2);
  await at(0.7, 0.7);
  await at(0.2, 0.7);
  await at(0.2, 0.7);
  await side.getByText("Cuadrante nuevo").waitFor();
  const area = page.locator(".measures dd").nth(1);
  // Saved corners are rounded to about 10 cm, which moves some square meters.
  const size = async () => Number.parseFloat(await area.innerText());
  const before = await size();
  // The middle of a side becomes a corner, and the right button removes it.
  await at(0.45, 0.2);
  await drag([0.45, 0.2], [0.45, 0.1]);
  const larger = await size();
  expect(larger - before).toBeGreaterThan(1);
  await at(0.45, 0.1, { button: "right" });
  expect(await size()).toBeCloseTo(before, 1);
  await page.getByRole("button", { name: "Deshacer", exact: true }).click();
  expect(await size()).toBeCloseTo(larger, 1);

  await side.getByRole("button", { name: "Proponer manzanas" }).click();
  await side.getByText("Manzana nueva").waitFor();
  await side.getByRole("button", { name: "Ver en el mapa" }).nth(1).click();
  await side.getByRole("button", { name: "Proponer 4 puntos" }).click();
  await Bun.sleep(500);
  expect(await side.getByText("Punto de muestreo nuevo").count()).toBe(4);
  await shot(page, "t10-proposals");

  await page.keyboard.press("l");
  await at(0.3, 0.9);
  await at(0.5, 0.9);
  await at(0.6, 0.8);
  await page.locator(".measures", { hasText: "Distancia total" }).waitFor();
  await shot(page, "t11-ruler");
  await page.keyboard.press("Escape");
  await Bun.sleep(100);
  expect(await page.locator(".measures").isHidden()).toBe(true);
  await page.keyboard.press("Escape");
  expect(
    await tool(page, "Seleccionar y editar").getAttribute("aria-pressed"),
  ).toBe("true");

  await page.keyboard.press("?");
  await page.getByRole("dialog").getByText("Atajos del teclado").waitFor();
  await shot(page, "t12-help");
  await page.keyboard.press("Escape");
  await side.getByRole("button", { name: "Descartar todo" }).click();
  await side.getByText("Todavía no hay cambios.").waitFor();
  await page.locator(".told").getByRole("button", { name: "Deshacer" }).click();
  await side.getByText("Cuadrante nuevo").waitFor();
  expect(problems).toEqual([]);
}, 60_000);

test("a file is reviewed on the map before saving it", async () => {
  const { page, problems } = await enter("Este", "iris@example.test");
  const square = (x: number) => {
    const [w, s] = [-99.14 + x / 1000, 19.43];
    const e = w + 0.004;
    const n = s + 0.004;
    return [
      [
        [w, s],
        [e, s],
        [e, n],
        [w, n],
        [w, s],
      ],
    ];
  };
  const file = (second: number) => ({
    name: "cuadrantes.geojson",
    mimeType: "application/geo+json",
    buffer: Buffer.from(
      JSON.stringify({
        type: "FeatureCollection",
        features: [0, second].map((x, i) => ({
          type: "Feature",
          properties: { codigo: `E-${i + 1}` },
          geometry: { type: "Polygon", coordinates: square(x) },
        })),
      }),
    ),
  });
  await page.getByRole("link", { name: "Cuadrantes" }).click();
  await page.getByRole("link", { name: "Importar cuadrantes" }).click();
  await page.locator("input[type=file]").setInputFiles(file(2));
  await page.getByText("Se encima con E-2.").waitFor();
  await page.locator("territory-map[data-ready]").waitFor();
  await shot(page, "t13-import-problem", { fullPage: true });
  await page.locator("input[type=file]").setInputFiles(file(4));
  await page.getByRole("button", { name: "Guardar 2 cuadrantes" }).click();
  await page.getByRole("button", { name: "E-2" }).waitFor();
  await shot(page, "t14-list");
  expect(problems).toEqual([]);
}, 60_000);
