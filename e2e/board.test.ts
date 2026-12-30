import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium, type Page } from "playwright";
import { api, enterAsAdmin, open, shot } from "./browser";
import { PASSWORD, startServer } from "./server";

let server: Awaited<ReturnType<typeof startServer>>;
let browser: Browser;

beforeAll(async () => {
  [server, browser] = await Promise.all([startServer(), chromium.launch()]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await server?.stop();
});

/** Quadrants in a row, each with one block, its sampling points and two release points. */
function town(center: string, sizes: number[]) {
  const item = (kind: string, code: string, place: object) => ({
    id: crypto.randomUUID(),
    kind,
    code,
    center_id: kind === "quadrant" ? center : null,
    place,
    before: null,
  });
  return sizes.flatMap((size, n) => {
    const west = -99.18 + n * 0.006;
    const [east, south, north] = [west + 0.006, 19.428, 19.438];
    const ring = [
      [west, south],
      [east, south],
      [east, north],
      [west, north],
      [west, south],
    ];
    const spot = (i: number, of: number) => ({
      spot: [west + 0.003, south + (0.01 * (i + 1)) / (of + 1)],
    });
    const name = `C-0${n + 1}`;
    return [
      item("quadrant", name, { area: [ring] }),
      item("block", `M-${n + 1}`, { area: [ring] }),
      ...Array.from({ length: size }, (_, i) =>
        item("sampling", `${name}-${i + 10}`, spot(i, size)),
      ),
      ...[0, 1].map((i) => item("release", `R-${n + 1}${i}`, spot(i, 2.5))),
    ];
  });
}

async function invite(page: Page, name: string, center: string) {
  const email = `${name.split(" ")[0]?.toLowerCase()}@example.test`;
  const { token } = await api<{ token: string }>(page, "/people/invitations", {
    email,
    display_name: name,
    role: "field",
    center_ids: [center],
  });
  const visitor = await browser.newPage();
  await visitor.goto(server.url);
  await api(visitor, "/links/accept", { token, password: PASSWORD });
  await visitor.close();
}

test("the week is handed out, moved, undone and repeated", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url, {
    viewport: { width: 1440, height: 900 },
  });
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const center = await api<{ id: string }>(page, "/centers", {
    code: "N1",
    name: "Norte",
  });
  await api(page, "/territory/save", {
    items: town(center.id, [12, 18, 9, 24, 36]),
    decisions: {},
    reason: "",
  });
  for (const name of ["Leo Paz", "Luz Mora", "Iván Cruz"])
    await invite(page, name, center.id);
  await page.reload();
  await page.getByRole("link", { name: "Asignación", exact: true }).click();
  // Next week, so every day is still to come.
  await page.getByRole("button", { name: "Semana siguiente" }).click();

  const lane = (name: string) => page.getByRole("region", { name });
  const day = (name: string, text: string) =>
    lane(name).locator(".slot").filter({ hasText: text });
  const card = (code: string, what = "visitas") =>
    page.getByRole("button", { name: new RegExp(`^${code}, ${what}`) });
  const panel = page.getByRole("dialog");
  await lane("Sin asignar").getByText("109 puntos").waitFor();
  await shot(page, "m16-board-empty");

  // On a day, and then only on a person, who gets it on the lightest day.
  await card("C-01").dragTo(day("Leo Paz", "mar "));
  await page.getByText(/^C-01 quedó con Leo Paz, mar /).waitFor();
  await day("Leo Paz", "mar ").locator("h3").getByText("12 puntos").waitFor();
  await card("C-02").dragTo(
    lane("Leo Paz").getByRole("heading", { name: "Leo Paz" }),
  );
  await day("Leo Paz", "lun ").locator("h3").getByText("18 puntos").waitFor();
  // Until then, the button undoes the one before.
  await page.getByText(/^C-02 quedó con Leo Paz, lun /).waitFor();
  await page.getByRole("button", { name: "Deshacer" }).click();
  await page.getByText("Todo quedó como estaba").waitFor();
  await lane("Sin asignar")
    .getByRole("button", { name: /^C-02, visitas/ })
    .waitFor();

  // Capsules are asked for the first time.
  await card("C-01", "liberaciones").dragTo(day("Luz Mora", "jue "));
  expect(
    await panel.getByRole("radio", { name: /^Luz Mora/ }).isChecked(),
  ).toBe(true);
  await panel.getByLabel("Cápsulas en cada punto").fill("150");
  await shot(page, "m16-move");
  // The next frame waits, so the person is always faster than the board.
  await page.evaluate(() => {
    const frame = window.requestAnimationFrame.bind(window);
    const forget = window.cancelAnimationFrame.bind(window);
    const held: (FrameRequestCallback | undefined)[] = [];
    window.requestAnimationFrame = (run) => held.push(run);
    window.cancelAnimationFrame = (id) => delete held[id - 1];
    Object.assign(window, {
      release() {
        window.requestAnimationFrame = frame;
        window.cancelAnimationFrame = forget;
        for (const run of held) run?.(performance.now());
      },
    });
  });
  await panel.getByRole("button", { name: "Asignar 2 puntos" }).click();
  await day("Luz Mora", "jue ").getByText("150 cápsulas").waitFor();

  // Only with the keyboard, part of a quadrant, and the focus stays on the card.
  await card("C-04").focus();
  await page.evaluate(() =>
    (window as unknown as { release(): void }).release(),
  );
  await page.waitForFunction(() =>
    document.activeElement?.ariaLabel?.startsWith("C-04, visitas"),
  );
  await page.keyboard.press("Enter");
  await panel.getByRole("radio", { name: /^Iván Cruz/ }).check();
  await panel.getByRole("radio", { name: /^vie / }).check();
  await panel.getByText("Todo el cuadrante, 24 puntos").waitFor();
  await panel.getByRole("button", { name: "Asignar 24 puntos" }).waitFor();
  await panel.getByRole("radio", { name: /^Solo una parte/ }).check();
  await panel.getByLabel("Cuántos puntos").fill("10");
  await panel.getByText("Ese día quedaría con 10 puntos.").waitFor();
  await panel.locator("point-map[data-ready]").waitFor();
  await page.waitForTimeout(400);
  await shot(page, "m16-part");
  await panel.getByRole("button", { name: "Asignar 10 puntos" }).click();
  await day("Iván Cruz", "vie ").locator("h3").getByText("10 puntos").waitFor();
  await page.waitForTimeout(400);
  expect(await page.evaluate(() => document.activeElement?.ariaLabel)).toBe(
    "C-04, visitas, 10 puntos",
  );

  // Someone rests: their days close, and what they had goes to the others.
  await page.getByRole("button", { name: "Iván Cruz" }).click();
  await panel.getByText("Vacaciones").click();
  const friday = await panel.getByLabel("Desde").inputValue();
  const end = new Date(`${friday}T12:00:00Z`);
  end.setUTCDate(end.getUTCDate() + 6);
  await panel.getByLabel("Hasta").fill(end.toISOString().slice(0, 10));
  await panel.getByRole("button", { name: "Agregar" }).click();
  await panel.getByText("Tiene 10 puntos en días que no estará.").waitFor();
  await shot(page, "m16-away");
  await panel.getByRole("button", { name: "Repartir entre los demás" }).click();
  await page.getByText("Lo pendiente quedó repartido").waitFor();
  expect(await lane("Iván Cruz").getByRole("listitem").count()).toBe(0);

  await page.getByRole("button", { name: "Visitas", exact: true }).click();
  await page.getByRole("button", { name: "Repartir", exact: true }).click();
  await panel.getByText("Leo Paz").waitFor();
  await page.waitForTimeout(400);
  await shot(page, "m16-share");
  await panel.getByRole("button", { name: "Repartir", exact: true }).click();
  await page.getByText("El trabajo quedó repartido.").waitFor();
  await page.getByRole("button", { name: "Todo", exact: true }).click();
  await lane("Sin asignar").getByText("8 puntos").waitFor();
  await page.waitForTimeout(400);
  await shot(page, "m16-board", { fullPage: true });
  await page.getByRole("button", { name: "Por día" }).click();
  await page.waitForTimeout(400);
  await shot(page, "m16-by-day", { fullPage: true });
  await page.getByRole("button", { name: "Por persona" }).click();

  // The one in the middle, found by where it is.
  await page.getByRole("button", { name: "Mapa", exact: true }).click();
  await page.locator(".on-map point-map[data-ready]").waitFor();
  await page.waitForTimeout(400);
  await page.locator(".on-map canvas").click();
  await page
    .getByRole("region", { name: "Trabajo del cuadrante" })
    .getByRole("button", { name: /^C-03, visitas, 9 puntos/ })
    .waitFor();
  await page.waitForTimeout(400);
  await shot(page, "m16-map");
  await page.getByRole("button", { name: "Por persona" }).click();

  await page.getByRole("button", { name: "Cambios" }).click();
  await panel.getByText(/^C-01, 12 visitas: para Leo Paz, mar /).waitFor();
  await panel.getByText("Deshecho").waitFor();
  await shot(page, "m16-changes");
  await panel.getByRole("button", { name: "Cerrar" }).click();

  // The week after starts like this one.
  await page.getByRole("button", { name: "Semana siguiente" }).click();
  await lane("Sin asignar").getByText("109 puntos").waitFor();
  let asked = 0;
  page.on("request", (request) => {
    if (request.url().endsWith("/api/board/copy")) asked++;
  });
  await page.getByRole("button", { name: "Repetir semana" }).click();
  await panel.getByLabel("Cuántas semanas").selectOption("3");
  await panel.getByText("Luz Mora").waitFor();
  await page.waitForTimeout(300);
  // Once for each number of weeks, and not again.
  expect(asked).toBeLessThanOrEqual(2);
  await shot(page, "m16-repeat");
  await panel.getByRole("button", { name: "Repetir", exact: true }).click();
  await page.getByText("La semana quedó repetida.").waitFor();
  await day("Leo Paz", "mar ").getByRole("button", { name: /^C-01/ }).waitFor();

  await page.setViewportSize({ width: 375, height: 800 });
  await page.waitForTimeout(300);
  await shot(page, "m16-phone");
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.waitForTimeout(400);
  await shot(page, "m16-dark");
  expect(problems).toEqual([]);

  // Someone else changed the plan: it is said, and the board shows the truth.
  await page.route("**/api/board/moves", (route) =>
    route.fulfill({ status: 409, json: { code: "plan_changed" } }),
  );
  await card("C-01").first().dragTo(day("Luz Mora", "vie "));
  await page.getByText("Alguien más cambió el plan.").waitFor();
  await day("Leo Paz", "mar ").getByRole("button", { name: /^C-01/ }).waitFor();
}, 90_000);
