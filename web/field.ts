// The weather between the corners of the grid.

export type Corner = {
  lat: number;
  lon: number;
  value: number;
  /** Speed and degrees from the north of where the wind comes from. */
  wind: number;
  from: number;
};

/** Corners in a degree, as in the server. */
const CORNERS = 20;
/** Pixels on each side of a square. */
const PIXELS = 24;

type Mix = (
  y: number,
  x: number,
) => { corner: Corner; weight: number }[] | undefined;

/** Finds the four corners around a place, counted in squares, and how near each one is. */
function mixer(corners: Corner[]): Mix {
  const key = (y: number, x: number) => `${y},${x}`;
  const known = new Map(
    corners.map((c) => [
      key(Math.round(c.lat * CORNERS), Math.round(c.lon * CORNERS)),
      c,
    ]),
  );
  return (y, x) => {
    const [south, west] = [Math.floor(y), Math.floor(x)];
    const [up, right] = [y - south, x - west];
    const parts = [];
    for (const [dy, dx, weight] of [
      [0, 0, (1 - up) * (1 - right)],
      [0, 1, (1 - up) * right],
      [1, 0, up * (1 - right)],
      [1, 1, up * right],
    ] as const) {
      if (weight === 0) continue;
      const corner = known.get(key(south + dy, west + dx));
      // Outside of what is known nothing is painted.
      if (!corner) return;
      parts.push({ corner, weight });
    }
    return parts;
  };
}

const total = (
  parts: { corner: Corner; weight: number }[],
  read: (c: Corner) => number,
) => parts.reduce((sum, { corner, weight }) => sum + read(corner) * weight, 0);

/** The value in each place, and the direction where the wind goes. Places outside of the grid are left out. */
export function at(corners: Corner[], places: [number, number][]) {
  const mix = mixer(corners);
  return places.flatMap(([lat, lon]) => {
    const parts = mix(lat * CORNERS, lon * CORNERS);
    if (!parts) return [];
    const toward = (c: Corner) => ((c.from + 180) * Math.PI) / 180;
    const x = total(parts, (c) => c.wind * Math.sin(toward(c)));
    const y = total(parts, (c) => c.wind * Math.cos(toward(c)));
    const to = ((Math.atan2(x, y) * 180) / Math.PI + 360) % 360;
    return [{ lat, lon, to, value: total(parts, (c) => c.value) }];
  });
}

/** `#1a5dff` */
const channels = (color: string) =>
  [1, 3, 5].map((start) => Number.parseInt(color.slice(start, start + 2), 16));

/** A picture of the whole grid, and where its corners go in the map. */
export function field(
  corners: Corner[],
  low: number,
  high: number,
  shades: [string, string],
) {
  if (!corners.length) return;
  const rows = corners.map((c) => Math.round(c.lat * CORNERS));
  const columns = corners.map((c) => Math.round(c.lon * CORNERS));
  const [south, north] = [Math.min(...rows), Math.max(...rows)];
  const [west, east] = [Math.min(...columns), Math.max(...columns)];
  if (south === north || west === east) return;
  const canvas = document.createElement("canvas");
  canvas.width = (east - west) * PIXELS;
  canvas.height = (north - south) * PIXELS;
  const pen = canvas.getContext("2d");
  if (!pen) return;
  const picture = pen.createImageData(canvas.width, canvas.height);
  const mix = mixer(corners);
  const [first, last] = shades.map(channels) as [number[], number[]];
  for (let y = 0; y < canvas.height; y++) {
    for (let x = 0; x < canvas.width; x++) {
      const parts = mix(north - (y + 0.5) / PIXELS, west + (x + 0.5) / PIXELS);
      if (!parts) continue;
      const share = (total(parts, (c) => c.value) - low) / (high - low);
      const at = (y * canvas.width + x) * 4;
      for (let i = 0; i < 3; i++) {
        const [from = 0, to = 0] = [first[i], last[i]];
        picture.data[at + i] = from + (to - from) * share;
      }
      picture.data[at + 3] = 255;
    }
  }
  pen.putImageData(picture, 0, 0);
  const place = (row: number, column: number): [number, number] => [
    column / CORNERS,
    row / CORNERS,
  ];
  return {
    canvas,
    coordinates: [
      place(north, west),
      place(north, east),
      place(south, east),
      place(south, west),
    ] as [
      [number, number],
      [number, number],
      [number, number],
      [number, number],
    ],
  };
}
