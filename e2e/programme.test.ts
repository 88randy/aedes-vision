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

test("the programme sheet puts every quadrant of a center side by side", async () => {
  await server.createAdmin("Centro Norte", "eva@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "eva@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "CN",
    name: "Centro Norte",
  });

  // Two quadrants: one worked on, one with nothing saved in the period.
  const west = -99.14;
  const south = 19.428;
  const box = (x: number, y: number, side: number) => [
    [
      [west + x, south + y],
      [west + x + side, south + y],
      [west + x + side, south + y + side],
      [west + x, south + y + side],
      [west + x, south + y],
    ],
  ];
  const [one, two, block] = [
    crypto.randomUUID(),
    crypto.randomUUID(),
    crypto.randomUUID(),
  ];
  await api(page, "/territory/save", {
    items: [
      {
        id: one,
        kind: "quadrant",
        code: "C-1",
        center_id: center.id,
        place: { area: box(0, 0, 0.01) },
        before: null,
      },
      {
        id: two,
        kind: "quadrant",
        code: "C-2",
        center_id: center.id,
        place: { area: box(0.02, 0.02, 0.01) },
        before: null,
      },
      {
        id: block,
        kind: "block",
        code: "C-1-M1",
        center_id: center.id,
        place: { area: box(0.001, 0.001, 0.004) },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });
  await api(page, "/territory/save", {
    items: [
      {
        id: crypto.randomUUID(),
        kind: "release",
        code: "L-1",
        center_id: center.id,
        place: { spot: [west + 0.002, south + 0.002] },
        before: null,
      },
    ],
    decisions: {},
    reason: "",
  });

  // Mosquitoes of the first quadrant, tested this week.
  const days: { today: string }[] = await server.db`
    select to_char((now() at time zone time_zone)::date, 'YYYY-MM-DD') as today
    from center_calendar where center_id = ${center.id}`;
  const today = days[0]?.today ?? "";
  await api(page, "/pcr/samples", {
    center_id: center.id,
    source: { quadrant: one },
    stage: "adult",
    collected_on: today,
    quantity: 40,
  });
  const samples = await page.evaluate(
    async (id: string) =>
      (await (
        await fetch(`/api/pcr/samples?center_id=${id}&state=new`)
      ).json()) as { rows: { id: string }[] },
    center.id,
  );
  await api(page, "/pcr/tests", {
    tests: [
      {
        sample_id: samples.rows[0]?.id,
        positive: 30,
        negative: 10,
        invalid: 0,
      },
    ],
    tested_on: today,
  });

  await page.goto("/programa");
  await page.getByRole("heading", { name: "Informe del programa" }).waitFor();
  await page.getByText("Corte de datos").waitFor();
  const worked = page.getByRole("row").filter({ hasText: "C-1" });
  await worked.getByRole("cell", { name: "75 % de 40" }).waitFor();
  await worked.getByText("Arriba del objetivo").waitFor();
  const quiet = page.getByRole("row").filter({ hasText: "C-2" });
  await quiet.getByText("Sin datos").waitFor();
  await page.getByText("Cómo se calcula cada indicador").waitFor();
  await shot(page, "w74-programme", { fullPage: true });

  // The table can be ordered by any figure, and what is missing stays at the bottom.
  await page.getByRole("button", { name: "Wolbachia", exact: true }).click();
  const codes = await page.locator("tbody th").allInnerTexts();
  expect(codes[0]?.startsWith("C-1")).toBe(true);

  // The same figures come out as a file, one row for each quadrant and week.
  const file = await page.evaluate(
    async (id: { center: string; from: string; to: string }) => {
      const reply = await fetch(
        `/api/programme.csv?center_id=${id.center}&from=${id.from}&to=${id.to}&language=es`,
      );
      return { status: reply.status, text: await reply.text() };
    },
    { center: center.id, from: today, to: today },
  );
  expect(file.status).toBe(200);
  expect(file.text).toContain("Cuadrante");
  expect(file.text).toContain("C-2");
  expect(
    file.text.split("\n").filter((line) => line.includes("C-1")).length,
  ).toBeGreaterThan(0);

  // It reads the same on a phone, with nothing spilling over the side.
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.getByRole("heading", { name: "Informe del programa" }).waitFor();
  await page.waitForFunction(
    () => document.documentElement.scrollWidth <= innerWidth,
  );
  await shot(page, "w74-programme-phone", { fullPage: true });
  expect(problems).toEqual([]);
}, 120_000);
