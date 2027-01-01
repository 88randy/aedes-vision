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

test("the weekly sheet counts the ovitraps of each block as the guide does", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });

  // One quadrant with two blocks, and two ovitraps in each block.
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
  const quadrant = crypto.randomUUID();
  const blocks = [crypto.randomUUID(), crypto.randomUUID()];
  await api(page, "/territory/save", {
    items: [
      {
        id: quadrant,
        kind: "quadrant",
        code: "C-1",
        center_id: center.id,
        place: { area: box(0, 0, 0.01, 0.01) },
        before: null,
      },
      ...blocks.map((id, n) => ({
        id,
        kind: "block",
        code: `M-${n + 1}`,
        center_id: center.id,
        place: { area: box(0.001 + n * 0.005, 0.001, 0.003, 0.003) },
        before: null,
      })),
    ],
    decisions: {},
    reason: "",
  });
  for (const [n, block] of blocks.entries())
    await server.db`insert into sampling_point
        (id, organization_id, center_id, block_id, code, name, latitude, longitude)
      select gen_random_uuid(), ${organization}, ${center.id}, ${block}, v.code, 'Ovitrampa', 19.4292, -99.1382
      from (values (${`OV-${n}-1`}), (${`OV-${n}-2`})) as v (code)`;

  // Last week: three ovitraps read, 120 eggs in the first block and none in the second.
  const [person] =
    await server.db`select id, user_id from membership where organization_id = ${organization}`;
  const [device, workday] = [crypto.randomUUID(), crypto.randomUUID()];
  await server.db`insert into device
      (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at, created_by)
    values (${device}, ${organization}, ${person.id}, 'Moto', 'full', sha256('x'), now(), ${person.user_id})`;
  await server.db`insert into workday (id, organization_id, device_id, membership_id, started_at)
    values (${workday}, ${organization}, ${device}, ${person.id}, now())`;
  const points =
    await server.db`select id, code from sampling_point where organization_id = ${organization} order by code`;
  for (const [n, eggs] of [100, 20, 0].entries()) {
    const visit = crypto.randomUUID();
    await server.db`insert into visit (id, organization_id, center_id, point_id, workday_id, device_id,
        membership_id, result, has_eggs, bag_code, device_time, clock_offset_s, block_id)
      select ${visit}, ${organization}, ${center.id}, ${points[n].id}, ${workday}, ${device}, ${person.id},
        'collected', ${eggs > 0}, ${`B-${n}00001`}, date_trunc('week', now()) - interval '4 days', 0, p.block_id
      from sampling_point p where p.id = ${points[n].id}`;
    await server.db`insert into photo (id, organization_id, visit_id, width, height, created_by)
      values (${visit}, ${organization}, ${visit}, 9, 9, ${person.id})`;
    await server.db`insert into egg_count (id, organization_id, visit_id, photo_id, mark_x, mark_y, counted_by)
      values (${visit}, ${organization}, ${visit}, ${visit}, array_fill(1, array[${eggs}::int]),
        array_fill(1, array[${eggs}::int]), ${person.id})`;
  }

  await page.goto("/manzanas");
  await page.getByRole("heading", { name: "Manzanas", exact: true }).waitFor();
  await page
    .getByRole("heading", { name: "Vigilancia con ovitrampas, por manzana" })
    .waitFor();
  // Three ovitraps reviewed, two of them positive, 120 eggs over two reviewed blocks.
  const figure = async (label: string) =>
    (
      await page
        .locator("dl.figures .figure")
        .filter({ hasText: new RegExp(`^${label}`) })
        .locator("strong")
        .textContent()
    )?.trim();
  expect(await figure("Ovitrampas con huevos")).toBe("66.7 %");
  expect(await figure("Huevos por ovitrampa positiva")).toBe("60");
  expect(await figure("Huevos por manzana revisada")).toBe("60");
  expect(await figure("Huevos por manzana positiva")).toBe("120");
  expect(await figure("Manzanas revisadas")).toBe("2");
  const rows = page.getByRole("row");
  await rows
    .filter({ hasText: "M-1" })
    .getByRole("cell", { name: "Nueva" })
    .waitFor();
  await page.getByText("Manzanas sin revisar").waitFor({ state: "detached" });
  await shot(page, "w75-blocks", { fullPage: true });

  // The week before nobody worked, so there is nothing to work out.
  await page.getByRole("button", { name: "Semana anterior" }).click();
  await page
    .getByText("No hay indicadores que calcular", { exact: false })
    .waitFor();
  await page.getByText("Manzanas sin revisar").waitFor();
  await shot(page, "w75-blocks-empty", { fullPage: true });

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.getByRole("heading", { name: "Manzanas", exact: true }).waitFor();
  await page.waitForFunction(
    () => document.documentElement.scrollWidth <= innerWidth,
  );
  await shot(page, "w75-blocks-phone", { fullPage: true });
  expect(problems).toEqual([]);
}, 120_000);
