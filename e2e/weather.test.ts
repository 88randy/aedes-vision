import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
import { collect } from "./seed";
import { startServer } from "./server";
import { streets } from "./streets";

const DAY = 86_400_000;
/** Warmer every week until now, and cooler to the north, with wind from the northeast. */
const service = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  fetch(request) {
    const ask = new URL(request.url).searchParams;
    const list = (name: string) => (ask.get(name) ?? "").split(",").map(Number);
    const longitudes = list("longitude");
    const [past = 0] = list("past_days");
    const [next = 0] = list("forecast_days");
    const days = Array.from({ length: past + next }, (_, i) => i - past);
    const today = new Date().toLocaleDateString("sv", {
      timeZone: "America/Mexico_City",
    });
    const each = (value: (day: number) => number) => days.map(value);
    return Response.json(
      list("latitude").map((latitude, i) => {
        const place =
          (latitude - 19.4) * -40 + ((longitudes[i] ?? 0) + 99.1) * 30;
        const warm = (day: number) => 27 + day / 10 + place;
        return {
          daily: {
            time: each((day) => Date.parse(today) + day * DAY).map((at) =>
              new Date(at).toISOString().slice(0, 10),
            ),
            temperature_2m_mean: each(warm),
            temperature_2m_min: each((day) => warm(day) - 6.4),
            temperature_2m_max: each((day) => warm(day) + 5.8),
            precipitation_sum: each((day) => (day % 3 ? 0 : 4.2 + place)),
            wind_speed_10m_max: each((day) => 16 + (day % 5) + place),
            wind_direction_10m_dominant: each((day) => 45 + (day % 4) * 8),
          },
        };
      }),
    );
  },
});

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([
    startServer({ WEATHER_URL: `${service.url}v1/forecast`, WEATHER_KEY: "" }),
    chromium.launch(),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
  await service.stop(true);
});

test("the weather arrives alone and is compared with the eggs", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  await collect(server.db, organization, [
    ...Array.from({ length: 10 }, (_, i) => ({
      bag: `B-00001${i}`,
      hasEggs: true,
      eggs: 60 - i * 5,
      ago: `${(i + 1) * 7} days`,
    })),
    { bag: "B-000020", hasEggs: true, eggs: 40, ago: "7 days" },
    { bag: "B-000021", eggs: 0, ago: "7 days" },
  ]);
  // One release that the weather stopped, a week ago.
  const [area, point, plan] = [1, 2, 3].map(() => crypto.randomUUID());
  await server.db`insert into area (id, organization_id, center_id, kind, code)
    select ${area}, organization_id, id, 'quadrant', 'C-1' from center`;
  await server.db`insert into release_point (id, organization_id, center_id, quadrant_id, code, latitude, longitude)
    select ${point}, organization_id, id, ${area}, 'R-1', 19.4, -99.1 from center`;
  await server.db`insert into release_plan (id, organization_id, center_id, point_id, membership_id, due_on, quantity, created_by)
    select ${plan}, p.organization_id, p.center_id, p.id, w.membership_id, (now() at time zone 'America/Mexico_City')::date - 7, 300, w.membership_id
    from release_point p, workday w`;
  await server.db`insert into release (id, organization_id, center_id, point_id, plan_id, workday_id, device_id, membership_id,
      skipped, device_time, clock_offset_s)
    select ${plan}, p.organization_id, p.center_id, p.point_id, p.id, w.id, w.device_id, w.membership_id,
      'weather', p.due_on + interval '18 hours', 0 from release_plan p, workday w`;
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4, -99.1));
  // The server looks for weather when it starts, and then every ten minutes.
  await server.pause();
  await server.resume();
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 1280, height: 1500 },
  });
  await enterAsAdmin(page, "ana@example.test");
  const days = page.getByRole("group", { name: "Días" });
  for (let tries = 0; tries < 20; tries++) {
    const [{ count }] =
      await server.db`select count(*)::int as count from weather_day`;
    if (count > 0) break;
    await Bun.sleep(100);
  }
  await page.getByRole("link", { name: "Clima" }).click();
  await days.waitFor();
  expect(await days.innerText()).toContain("Pronóstico");
  await shot(page, "m12-now");

  await page.getByRole("button", { name: "Semana anterior" }).click();
  await page.locator("weather-map[data-ready]").waitFor();
  await page.getByText("Con huevos").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m12-week");
  const stopped = page.getByText("1 detenida por clima");
  for (const width of [1000, 1280]) {
    await page.setViewportSize({ width, height: 1500 });
    const outside = await stopped.evaluate((badge) => {
      const card = badge.closest(".sky-day") as Element;
      return (
        badge.getBoundingClientRect().right - card.getBoundingClientRect().right
      );
    });
    expect(outside).toBeLessThanOrEqual(0);
  }
  const heat = page.getByRole("row", { name: /^Temperatura/ });
  expect(await heat.innerText()).toContain("Con más calor, más huevos");
  await page.getByText(/^Compara \d+ semanas/).waitFor();

  await days.getByRole("button").nth(2).click();
  await page.getByRole("button", { name: "Viento", exact: true }).click();
  await page.getByText(/^Viento más fuerte del día, mar/).waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m12-wind");
  await page.getByRole("button", { name: "Lluvia", exact: true }).click();
  await page.waitForTimeout(300);
  await shot(page, "m12-rain");
  await page.getByRole("button", { name: "Liberaciones hechas" }).click();
  await page.getByText("Todavía no se puede comparar").waitFor();

  await page.emulateMedia({ colorScheme: "dark" });
  await page.reload();
  await page.locator("weather-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m12-dark");
  await page.emulateMedia({ colorScheme: "light" });
  await page.setViewportSize({ width: 390, height: 2000 });
  await page.reload();
  await page.locator("weather-map[data-ready]").waitFor();
  await page.waitForTimeout(300);
  await shot(page, "m12-small");
  const wide = await page.evaluate(
    () => document.documentElement.scrollWidth - innerWidth,
  );
  expect(wide).toBeLessThanOrEqual(0);
  expect(problems).toEqual([]);
}, 60_000);
