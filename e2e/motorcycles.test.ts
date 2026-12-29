import { afterAll, beforeAll, expect, test } from "bun:test";
import { type Browser, chromium } from "playwright";
import { draw, enterAsAdmin, open, shot } from "./browser";
import { startPhone } from "./phone";
import { startServer } from "./server";
import { team } from "./team";

let server: Awaited<ReturnType<typeof startServer>>;
let phone: Awaited<ReturnType<typeof startPhone>>;
let browser: Browser;

beforeAll(async () => {
  [server, phone, browser] = await Promise.all([
    startServer(),
    startPhone(),
    chromium.launch(),
  ]);
}, 30_000);

afterAll(async () => {
  await browser?.close();
  await phone?.stop();
  await server?.stop();
});

test("a motorcycle is signed for, fueled without signal and serviced", async () => {
  await server.createAdmin("Centro Norte", "ana@example.test");
  const { page, problems } = await open(browser, server.url);
  await enterAsAdmin(page, "ana@example.test");
  await page.getByRole("link", { name: "Ir a Centros" }).waitFor();
  const { mobile, tap, ...field } = await team(browser, page, phone.url);

  await page.goto("/ajustes");
  await page
    .getByLabel("Texto de la carta responsiva")
    .fill(
      "Recibo la moto en buen estado.\n\nLa cuido y la devuelvo cuando se me pida.",
    );
  await page.getByRole("button", { name: "Guardar ajustes" }).click();
  await page.getByText("Ajustes guardados.").waitFor();
  await shot(page, "m13-settings", { fullPage: true });
  await page.goto("/motos");
  await page.getByRole("button", { name: "Agregar moto" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByLabel("Placa").fill("abc-12");
  await panel.getByLabel("Marca y modelo").fill("Moto de prueba 150");
  await panel.getByLabel("Kilometraje actual").fill("12000");
  await panel.getByLabel("Cada cuántos km").fill("3000");
  await panel.getByLabel("Cada cuántos días").fill("90");
  await shot(page, "m11-new");
  await panel.getByRole("button", { name: "Agregar moto" }).click();
  await page.getByRole("button", { name: "Entregar moto" }).click();
  await panel.getByLabel("A quién").selectOption("Leo Paz");
  await panel
    .getByLabel("Cómo se entrega (opcional)")
    .fill("Espejo izquierdo rayado, con casco");
  await panel.getByRole("button", { name: "Entregar moto" }).click();
  await page.getByRole("heading", { name: "Carta responsiva" }).waitFor();
  await page.getByText("Recibo la moto en buen estado.").waitFor();
  await shot(page, "m11-paper");
  await page.emulateMedia({ media: "print" });
  await shot(page, "m11-paper-print");
  await page.emulateMedia({ media: "screen" });

  // The phone learns about the motorcycle when it sends or asks for something.
  await tap("Iniciar jornada");
  await mobile
    .getByRole("button", { name: "Registrar gasolina" })
    .waitFor({ timeout: 15_000 });
  await server.pause();
  // Signed without signal, and it reaches the paper later.
  await mobile.getByRole("button", { name: "Moto que recibiste" }).click();
  await mobile.getByText("Recibo la moto en buen estado.").waitFor();
  await draw(mobile);
  await shot(mobile, "s4-phone-sign", { fullPage: true });
  await tap("Guardar firma");
  await mobile.getByText("Firma guardada").waitFor();
  expect(await mobile.getByText("Por firmar").count()).toBe(0);
  for (const [liters, odometer] of [
    ["5.25", "12010"],
    ["5", "12210"],
  ] as const) {
    await tap("Registrar gasolina");
    await mobile.getByLabel("Litros").fill(liters);
    // Letter by letter, because a number that ends in a point is not a number yet.
    const cost = mobile.getByLabel("Importe");
    await cost.pressSequentially("126.50");
    expect(await cost.inputValue()).toBe("126.50");
    await mobile.getByLabel("Kilometraje").fill(odometer);
    await shot(mobile, "m11-phone-fuel", { fullPage: true });
    await tap("Guardar gasolina");
    await mobile.getByText("Gasolina guardada").waitFor();
  }
  await server.resume();
  await mobile.getByText("Todo está enviado").waitFor({ timeout: 15_000 });
  await shot(mobile, "m11-phone-home", { fullPage: true });

  await page.reload();
  await page.getByRole("img", { name: "Firma" }).waitFor();
  await shot(page, "s5-paper");
  await page.getByRole("link", { name: "Motos" }).first().click();
  await page.getByText("40 km/L").waitFor();
  await page.getByRole("link", { name: "ABC-12" }).click();
  await page.getByRole("button", { name: "Registrar servicio" }).click();
  await panel.getByLabel("Kilometraje").fill("12100");
  await panel.getByLabel("Costo (opcional)").fill("850.50");
  await panel.getByLabel("Qué se hizo").fill("Cambio de aceite y frenos");
  await shot(page, "m11-service");
  await panel.getByRole("button", { name: "Registrar servicio" }).click();
  await page.getByText("$850.50").waitFor();
  await page.getByText("en 2,890 km o en 90 días").waitFor();
  await shot(page, "m11-detail", { fullPage: true });

  await page.getByRole("button", { name: "Recibir de vuelta" }).click();
  await panel.getByLabel("Kilometraje").fill("15300");
  await panel.getByRole("button", { name: "Recibir de vuelta" }).click();
  await page.getByRole("heading", { name: "Devolución" }).waitFor();
  await page.getByText("Entregó: Leo Paz").waitFor();
  await shot(page, "s6-returned", { fullPage: true });
  await page.getByRole("link", { name: "Motos" }).first().click();
  await page.getByRole("heading", { name: "Por firmar" }).waitFor();
  await page.getByRole("link", { name: "ABC-12" }).click();
  await page.getByText("3,300 km", { exact: true }).waitFor();
  await page.getByText("Vencido").waitFor();
  await page.getByRole("link", { name: "Motos" }).last().click();
  await page.getByText("Disponible").waitFor();
  await shot(page, "m11-list");

  await page.getByRole("link", { name: "Gasolina" }).click();
  await page.getByText("10.25 L").waitFor();
  await page.getByRole("button", { name: "Anular" }).first().click();
  await panel.getByLabel("Motivo").fill("Ticket repetido");
  await panel.getByRole("button", { name: "Anular carga" }).click();
  await page.getByText("Anulada: Ticket repetido").waitFor();
  await shot(page, "m11-fuel", { fullPage: true });

  await page.setViewportSize({ width: 390, height: 800 });
  await shot(page, "m11-small-fuel", { fullPage: true });
  for (const [path, name] of [
    ["/gasolina", ""],
    ["/motos", "m11-small-list"],
  ] as const) {
    await page.goto(path);
    await page.getByRole("link", { name: "ABC-12" }).first().waitFor();
    if (name) await shot(page, name, { fullPage: true });
    const width = await page.evaluate(
      () => document.documentElement.scrollWidth,
    );
    expect(width).toBeLessThanOrEqual(390);
  }
  expect([...problems, ...field.problems]).toEqual([]);
}, 90_000);
