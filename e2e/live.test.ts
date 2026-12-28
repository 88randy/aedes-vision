import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { enterAsAdmin, open, shot } from "./browser";
import { startServer } from "./server";
import { streets } from "./streets";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

test("someone in the field is followed like a delivery", async () => {
  const organization = await server.createAdmin(
    "Centro Norte",
    "ana@example.test",
  );
  // One person moving with two points left, and another whose phone went quiet.
  // The last position is a minute and a half old, far from where the text changes.
  await server.db.unsafe(`
    insert into center (id, organization_id, code, name) values (gen_random_uuid(), '${organization}', 'C1', 'Norte');
    create temp table born as
      select gen_random_uuid() person, gen_random_uuid() membership, gen_random_uuid() device,
             gen_random_uuid() workday, name, email, minutes
      from (values ('Luz Mora', 'luz@example.test', 60), ('Leo Paz', 'leo@example.test', 60)) t (name, email, minutes);
    insert into app_user (id, email, display_name) select person, email, name from born;
    insert into membership (id, organization_id, user_id, role)
      select membership, '${organization}', person, 'field' from born;
    insert into device (id, organization_id, membership_id, name, location_mode, code_hash, code_expires_at,
                        last_seen_at, created_by)
      select device, '${organization}', membership, 'Moto', 'full', sha256(device::text::bytea), now(), now(), person
      from born;
    insert into workday (id, organization_id, device_id, membership_id, started_at)
      select workday, '${organization}', device, membership, now() - minutes * interval '1 minute' from born;
    insert into membership_center (organization_id, membership_id, center_id)
      select '${organization}', membership, c.id from born, center c where c.organization_id = '${organization}';
    insert into sampling_point (id, organization_id, center_id, code, name, latitude, longitude)
      select gen_random_uuid(), '${organization}', c.id, 'P-' || n, 'Casa ' || n, 19.4 + n * 0.002, -99.1
      from center c, generate_series(1, 5) n where c.organization_id = '${organization}';
    insert into assignment (id, organization_id, center_id, point_id, membership_id, due_on, created_by)
      select gen_random_uuid(), p.organization_id, p.center_id, p.id, b.membership,
             (b.started at time zone 'America/Mexico_City')::date, b.person
      from sampling_point p, (select *, now() - interval '1 hour' started from born where name = 'Luz Mora') b;
    insert into visit (id, organization_id, center_id, point_id, assignment_id, workday_id, device_id, membership_id,
                       result, has_eggs, bag_code, latitude, longitude, device_time, clock_offset_s)
      select gen_random_uuid(), p.organization_id, p.center_id, p.id, a.id, b.workday, b.device, b.membership,
             (case p.code when 'P-2' then 'closed' else 'collected' end)::visit_result,
             case when p.code <> 'P-2' then p.code = 'P-1' end, case when p.code <> 'P-2' then 'B-' || p.code end,
             p.latitude, p.longitude, now() - (50 - right(p.code, 1)::int * 12) * interval '1 minute', 0
      from sampling_point p join assignment a on a.point_id = p.id, born b
      where b.name = 'Luz Mora' and p.code < 'P-4';
    insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
      select '${organization}', workday, now() - (60.5 - n) * interval '1 minute', 19.4 + n * 0.0001,
             -99.1 + sin(n / 4.0) * 0.001
      from born, generate_series(1, 59) n where name = 'Luz Mora';
    insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
      select '${organization}', workday, now() - interval '25 minutes', 19.404, -99.108 from born where name = 'Leo Paz'`);
  await Bun.write(`${server.files}/map.pmtiles`, streets(19.4, -99.1));
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 1440, height: 900 },
  });
  await enterAsAdmin(page, "ana@example.test");
  // Near midnight the workday belongs to yesterday.
  await page.getByRole("link", { name: "Visitas" }).click();
  await page.getByRole("link", { name: "Recorridos" }).click();
  const [row] = await server.db`
    select (started_at at time zone 'America/Mexico_City')::date::text as day from workday limit 1`;
  await page.getByLabel("Día").fill(row.day);

  const luz = page.locator(".people button", { hasText: "Luz Mora" });
  await luz.getByText("3 de 5 puntos").waitFor();
  await luz.getByText("Última posición hace 1 min").waitFor();
  const leo = page.locator(".people button", { hasText: "Leo Paz" });
  await leo.getByText("Última posición hace 25 min").waitFor();
  await page.locator("live-map[data-ready]").waitFor();
  expect(await page.locator(".rider.fresh").innerText()).toBe("LM");
  expect(await page.locator(".rider.stale").innerText()).toBe("LP");
  await page.waitForTimeout(300);
  await shot(page, "v1-everyone");

  // From the map or from the list.
  await page.getByRole("button", { name: "Ver a Luz Mora" }).click();
  await page.getByText("Punto pendiente más cercano: Casa 4").waitFor();
  await page.getByText("Teléfono conectado hace un momento").waitFor();
  const stops = page.locator(".way li");
  expect(await stops.count()).toBe(6);
  expect(await stops.nth(1).innerText()).toContain("Papeleta con huevos");
  expect(await stops.nth(2).innerText()).toContain("Casa cerrada");
  await page.waitForTimeout(900);
  await shot(page, "v2-person");

  // A new position arrives without touching anything.
  const rider = page.locator(".rider.fresh");
  const before = await rider.boundingBox();
  await server.db`
    insert into track_point (organization_id, workday_id, recorded_at, latitude, longitude)
    select organization_id, workday_id, now(), 19.4095, -99.1 from track_point order by recorded_at desc limit 1`;
  await page.evaluate(() =>
    document.dispatchEvent(new Event("visibilitychange", { bubbles: true })),
  );
  await page.getByText("Punto pendiente más cercano: Casa 5").waitFor();
  await page.waitForTimeout(1200);
  expect(await rider.boundingBox()).not.toEqual(before);

  // The workday can be repeated from any moment.
  const moment = page.getByLabel("Momento del recorrido");
  await moment.fill("300");
  await page.getByText("Repetición del recorrido").waitFor();
  expect(await page.locator(".way li.later").count()).toBeGreaterThan(2);
  await page.waitForTimeout(300);
  await shot(page, "v3-replay");
  await page.getByRole("button", { name: "Repetir el recorrido" }).click();
  await page.waitForTimeout(500);
  await page.getByRole("button", { name: "Pausar" }).click();
  expect(Number(await moment.inputValue())).toBeGreaterThan(300);
  await moment.fill("600");
  await page.getByText("Punto pendiente más cercano: Casa 5").waitFor();

  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForTimeout(700);
  await shot(page, "v4-narrow", { fullPage: true });
  await page.getByRole("button", { name: "Todos" }).click();
  await leo.click();
  await page.getByText("En campo", { exact: true }).waitFor();
  expect(problems).toEqual([]);
}, 60_000);
