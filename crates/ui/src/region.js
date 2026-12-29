// What the device knows about languages, countries, money and time zones.
const clocks = new Map();

/** Seconds ahead of UTC in this time zone at that moment. An empty zone is the one of the device. */
export function ahead(zone, milliseconds) {
  try {
    if (!clocks.has(zone)) {
      const numbers = {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
      };
      clocks.set(
        zone,
        new Intl.DateTimeFormat("sv-SE", {
          ...numbers,
          hourCycle: "h23",
          timeZone: zone || undefined,
        }),
      );
    }
    const local = Date.parse(
      `${clocks.get(zone).format(milliseconds).replace(" ", "T")}Z`,
    );
    return Math.round((local - Math.floor(milliseconds / 1000) * 1000) / 1000);
  } catch {
    // A zone that only the server knows.
    return -new Date(milliseconds).getTimezoneOffset() * 60;
  }
}

/** Between thousands, before decimals, around an amount, how many decimals it has, and if the day has 12 hours. */
export function marks(locale, currency) {
  const find = (parts, type) =>
    parts.find((part) => part.type === type)?.value ?? "";
  const numbers = new Intl.NumberFormat(locale, {
    useGrouping: "always",
  }).formatToParts(1234567.8);
  const money = new Intl.NumberFormat(locale, {
    style: "currency",
    currency,
    currencyDisplay: "narrowSymbol",
  });
  const parts = money.formatToParts(1);
  const at = parts.findIndex((part) => part.type === "integer");
  const around = (some) =>
    some
      .filter((part) => part.type === "currency" || part.type === "literal")
      .map((part) => part.value)
      .join("");
  const { hour12 } = new Intl.DateTimeFormat(locale, {
    hour: "numeric",
  }).resolvedOptions();
  return [
    find(numbers, "group"),
    find(numbers, "decimal"),
    around(parts.slice(0, at)),
    around(parts.slice(at)),
    String(money.resolvedOptions().maximumFractionDigits),
    hour12 ? "12" : "24",
  ];
}

/** `type` is "region" or "currency". */
export function names(language, type, codes) {
  const known = new Intl.DisplayNames(language, { type });
  return codes.map((code) => known.of(code) ?? code);
}

/** The ones of a country, when the browser knows them. */
export function zonesOf(country) {
  const place = new Intl.Locale(`und-${country}`);
  return place.getTimeZones?.() ?? place.timeZones ?? [];
}

export const zones = () => Intl.supportedValuesOf?.("timeZone") ?? [];

export const deviceZone = () =>
  Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";

/** For the maps and for whoever reads the page aloud. */
export function mark(language, units, home) {
  const page = document.documentElement;
  page.lang = language;
  page.dataset.units = units;
  page.dataset.home = home;
}
