// Sizes shown while drawing. The server measures again what it saves.
const RADIUS = 6_371_008.8;
const radians = (degrees: number) => (degrees * Math.PI) / 180;

export function distance(a: number[], b: number[]): number {
  const [lon1 = 0, lat1 = 0] = a.map(radians);
  const [lon2 = 0, lat2 = 0] = b.map(radians);
  const h =
    Math.sin((lat2 - lat1) / 2) ** 2 +
    Math.cos(lat1) * Math.cos(lat2) * Math.sin((lon2 - lon1) / 2) ** 2;
  return 2 * RADIUS * Math.asin(Math.min(1, Math.sqrt(h)));
}

export type Side = { meters: number; middle: [number, number] };

export function sides(path: number[][]): Side[] {
  return path
    .slice(1)
    .map((end, i) => {
      const start = path[i] ?? end;
      const middle = (axis: number) =>
        ((start[axis] ?? 0) + (end[axis] ?? 0)) / 2;
      return {
        meters: distance(start, end),
        middle: [middle(0), middle(1)] as [number, number],
      };
    })
    .filter((side) => side.meters > 0);
}

/** Of a closed ring. */
export function area(ring: number[][]): number {
  let sum = 0;
  for (let i = 1; i < ring.length; i++) {
    const [lon1 = 0, lat1 = 0] = (ring[i - 1] ?? []).map(radians);
    const [lon2 = 0, lat2 = 0] = (ring[i] ?? []).map(radians);
    sum += (lon2 - lon1) * (2 + Math.sin(lat1) + Math.sin(lat2));
  }
  return Math.abs((sum * RADIUS * RADIUS) / 2);
}

// Bun runs the tests without a page.
const page = () => globalThis.document?.documentElement;
const isImperial = () => page()?.dataset.units === "imperial";

const format = (value: number, decimals = 0) =>
  value.toLocaleString(page()?.lang || "es-MX", {
    maximumFractionDigits: decimals,
  });

const FOOT = 0.3048;
const MILE = 1609.344;
const ACRE = 4046.8564224;

/** `48 m`, `1.39 km`, `157 ft`, `0.86 mi` */
export function length(meters: number, imperial = isImperial()) {
  if (imperial) {
    return meters >= MILE / 4
      ? `${format(meters / MILE, 2)} mi`
      : `${format(meters / FOOT)} ft`;
  }
  return meters >= 1000
    ? `${format(meters / 1000, 2)} km`
    : `${format(meters, meters < 10 ? 1 : 0)} m`;
}

/** `850 m²`, `12.24 ha (122,438 m²)`, `9,149 ft²`, `30.25 acres` */
export function surface(m2: number, imperial = isImperial()) {
  if (imperial) {
    return m2 >= ACRE
      ? `${format(m2 / ACRE, 2)} acres`
      : `${format(m2 / FOOT ** 2)} ft²`;
  }
  return m2 >= 10_000
    ? `${format(m2 / 10_000, 2)} ha (${format(m2)} m²)`
    : `${format(m2)} m²`;
}
