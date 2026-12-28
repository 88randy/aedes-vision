import type { Browser, Page } from "playwright";
import { api, open } from "./browser";
import { PASSWORD } from "./server";

/** A center with someone of the field staff and their phone already connected. */
export async function team(browser: Browser, page: Page, phoneUrl: string) {
  const server = new URL(page.url()).origin;
  const center = await api<{ id: string }>(page, "/centers", {
    code: "N1",
    name: "Norte",
  });
  const { token } = await api<{ token: string }>(page, "/people/invitations", {
    email: "leo@example.test",
    display_name: "Leo Paz",
    role: "field",
    center_ids: [center.id],
  });
  const visitor = await browser.newPage();
  await visitor.goto(server);
  await api(visitor, "/links/accept", { token, password: PASSWORD });
  await visitor.close();
  const people = await page.request.get(`${server}/api/devices/people`);
  const [person] = (await people.json()) as { id: string }[];
  if (!person) throw new Error("the person did not join");
  const { code } = await api<{ code: string }>(page, "/devices", {
    person_id: person.id,
    name: "Moto 1",
    location_mode: "visits",
  });
  const field = await open(browser, phoneUrl, {
    viewport: { width: 360, height: 740 },
    geolocation: { latitude: 19.4326, longitude: -99.1332, accuracy: 6 },
    permissions: ["geolocation"],
  });
  field.page.once("dialog", (dialog) =>
    dialog.accept(`aedes:1:${server}#${code}`),
  );
  await field.page.getByRole("button", { name: "Escanear código" }).click();
  return {
    center: center.id,
    person: person.id,
    mobile: field.page,
    problems: field.problems,
    tap: (name: string) =>
      field.page.getByRole("button", { name, exact: true }).click(),
  };
}
