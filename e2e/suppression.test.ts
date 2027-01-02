import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { api, enterAsAdmin, open, shot } from "./browser";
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

test("a suppression center reads its hatching, its adult traps and its control zone", async () => {
  const organization = await server.createAdmin(
    "Centro Sur",
    "ana@example.test",
  );
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CS",
    name: "Centro Sur",
  });

  // A treated quadrant with a block, and a control quadrant beside it.
  const west = -99.14;
  const south = 19.428;
  const box = (x: number, y: number, wide: number, tall: number) => [
    [
      [west + x, south + y],
      [west + x + wide, south + y],
      [west + x + wide, south + y + tall],
      [west + x, south + y + tall],
      [west + x, south + y],
    ],
  ];
  const [treated, control, block] = [
    crypto.randomUUID(),
    crypto.randomUUID(),
    crypto.randomUUID(),
  ];
  await api(page, "/territory/save", {
    items: [
      {
        id: treated,
        kind: "quadrant",
        code: "C-1",
        center_id: center.id,
        place: { area: box(0, 0, 0.01, 0.01) },
        before: null,
      },
      {
        id: control,
        kind: "quadrant",
        code: "C-2",
        center_id: center.id,
        place: { area: box(0.02, 0, 0.01, 0.01) },
        before: null,
      },
      {
        id: block,
        kind: "block",
        code: "M-1",
        center_id: center.id,
        place: { area: box(0.001, 0.001, 0.003, 0.003) },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });
  await server.db`update center set strategy = 'suppression' where id = ${center.id}`;
  await server.db`update area set is_control = true where id = ${control}`;
  await server.db`insert into sampling_point
      (id, organization_id, center_id, block_id, code, name, latitude, longitude)
    values (gen_random_uuid(), ${organization}, ${center.id}, ${block}, 'OV-1', 'Ovitrampa', 19.4292, -99.1382)`;

  // The lab counted 100 eggs in the treated zone and watched 9 of them hatch.
  const [person] =
    await server.db`select id, user_id from membership where organization_id = ${organization}`;
  const [device, workday, visit] = [
    crypto.randomUUID(),
    crypto.randomUUID(),
    crypto.randomUUID(),
  ];
  await server.db`insert into device
      (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
    values (${device}, ${organization}, ${person.id}, 'Moto', 'full', sha256('x'), now(), ${person.user_id})`;
  await server.db`insert into workday (id, organization_id, device_id, membership_id, started_at)
    values (${workday}, ${organization}, ${device}, ${person.id}, now())`;
  const [point] =
    await server.db`select id from sampling_point where organization_id = ${organization} and code = 'OV-1'`;
  await server.db`insert into visit (id, organization_id, center_id, point_id, workday_id, device_id,
      membership_id, result, has_eggs, bag_code, device_time, clock_offset_s, block_id)
    values (${visit}, ${organization}, ${center.id}, ${point.id}, ${workday}, ${device}, ${person.id},
      'collected', true, 'B-100001', date_trunc('week', now()) - interval '4 days', 0, ${block})`;
  await server.db`insert into photo (id, organization_id, visit_id, width, height, created_by)
    values (${visit}, ${organization}, ${visit}, 9, 9, ${person.id})`;
  await server.db`insert into egg_count
      (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by, hatched)
    values (${visit}, ${organization}, ${visit}, ${visit}, array_fill(1, array[100]),
      array_fill(1, array[100]), ${person.id}, 9)`;

  await page.goto("/supresion");
  await page.getByRole("heading", { name: "Supresión", exact: true }).waitFor();
  await page
    .getByRole("heading", {
      name: "Supresión: eclosión, adultos y liberación de machos",
    })
    .waitFor();
  const figure = async (label: string) =>
    (
      await page
        .locator("dl.figures .figure")
        .filter({ hasText: new RegExp(`^${label}`) })
        .locator("strong")
        .textContent()
    )?.trim();
  expect(await figure("Huevos que eclosionan")).toBe("9 %");
  expect(await figure("Huevos observados")).toBe("100");
  await page
    .getByText("Este centro todavía no tiene trampas de adultos", {
      exact: false,
    })
    .waitFor();

  // A trap of the treated zone, and a collection of one night with 3 females.
  await page.getByRole("button", { name: "Agregar trampa" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Código").fill("BG-1");
  await panel.getByLabel("Nombre").fill("Parque");
  await panel.getByLabel("Latitud").fill("19.4292");
  await panel.getByLabel("Longitud").fill("-99.1382");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByRole("rowheader", { name: "BG-1" }).waitFor();

  await page.getByRole("button", { name: "Registrar colecta" }).click();
  await panel.getByLabel("Hembras").fill("3");
  await panel.getByLabel("Machos").fill("1");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByRole("cell", { name: "Aedes aegypti" }).waitFor();
  expect(await figure("Hembras por trampa y noche")).toBe("3");

  // Males released over the treated zone, never over its control.
  await page
    .getByRole("button", { name: "Registrar liberación de machos" })
    .click();
  await panel.getByLabel("Machos liberados").fill("20000");
  const quadrants = await panel.getByRole("combobox").first().innerText();
  expect(quadrants).toContain("C-1");
  expect(quadrants).not.toContain("C-2");
  await panel.getByRole("button", { name: "Guardar" }).click();
  await panel.waitFor({ state: "detached" });
  await page.getByText("20,000 machos en 1 semana").waitFor();
  expect(await figure("Machos silvestres por trampa y noche")).toBe("1");
  await shot(page, "w76-suppression", { fullPage: true });

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.getByRole("heading", { name: "Supresión", exact: true }).waitFor();
  await shot(page, "w76-suppression-phone", { fullPage: true });
  await page.waitForFunction(
    () => document.documentElement.scrollWidth <= innerWidth,
  );
  expect(problems).toEqual([]);
}, 120_000);
