// A very small street map, written by hand: one tile over the points of the tests.

const text = new TextEncoder();

function varint(value: number): number[] {
  const bytes: number[] = [];
  while (value > 127) {
    bytes.push((value % 128) + 128);
    value = Math.floor(value / 128);
  }
  return [...bytes, value];
}
const number = (field: number, value: number) => [
  ...varint(field * 8),
  ...varint(value),
];
const bytes = (field: number, value: number[]) => [
  ...varint(field * 8 + 2),
  ...varint(value.length),
  ...value,
];
const words = (field: number, value: string) =>
  bytes(field, [...text.encode(value)]);
const zigzag = (value: number) =>
  varint(value < 0 ? -value * 2 - 1 : value * 2);

type Place = [x: number, y: number];

/** A layer of the Mapbox vector tile format, version 2. */
function layer(
  name: string,
  shape: "line" | "area",
  properties: Record<string, string>,
  figures: Place[][],
) {
  const features = figures.flatMap((places) => {
    let [x, y] = [0, 0];
    const steps = places.map(([nextX, nextY]) => {
      const step = [...zigzag(nextX - x), ...zigzag(nextY - y)];
      [x, y] = [nextX, nextY];
      return step;
    });
    const geometry = [
      ...varint(9),
      ...(steps[0] ?? []),
      ...varint((steps.length - 1) * 8 + 2),
      ...steps.slice(1).flat(),
      ...(shape === "area" ? varint(15) : []),
    ];
    const tags = Object.keys(properties).flatMap((_, i) => [i, i]);
    return bytes(2, [
      ...bytes(2, tags),
      ...number(3, shape === "area" ? 3 : 2),
      ...bytes(4, geometry),
    ]);
  });
  return bytes(3, [
    ...number(15, 2),
    ...words(1, name),
    ...features,
    ...Object.keys(properties).flatMap((key) => words(3, key)),
    ...Object.values(properties).flatMap((v) => bytes(4, words(1, v))),
    ...number(5, 4096),
  ]);
}

const ZOOM = 12;

/** The PMTiles archive, version 3, with the tile of a place. */
export function streets(latitude: number, longitude: number) {
  const side = 2 ** ZOOM;
  const radians = (latitude * Math.PI) / 180;
  const [x, y] = [
    Math.floor(((longitude + 180) / 360) * side),
    Math.floor(((1 - Math.asinh(Math.tan(radians)) / Math.PI) / 2) * side),
  ];
  const across = Array.from({ length: 16 }, (_, i) => i * 256 + 128);
  const tile = [
    ...layer("water", "area", { kind: "lake" }, [
      [
        [1900, 900],
        [2500, 1000],
        [2300, 1500],
        [1800, 1400],
      ],
    ]),
    ...layer("landuse", "area", { kind: "park" }, [
      [
        [2600, 2200],
        [3200, 2200],
        [3200, 2700],
        [2600, 2700],
      ],
    ]),
    ...layer(
      "roads",
      "line",
      { kind: "minor_road", name: "Calle de prueba" },
      across.flatMap((at): Place[][] => [
        [
          [0, at],
          [4096, at],
        ],
        [
          [at, 0],
          [at, 4096],
        ],
      ]),
    ),
  ];
  // The position of the tile along a Hilbert curve, after all the smaller zooms.
  let id = (4 ** ZOOM - 1) / 3;
  let [tx, ty] = [x, y];
  for (let s = side / 2; s > 0; s /= 2) {
    const rx = tx & s ? 1 : 0;
    const ry = ty & s ? 1 : 0;
    id += s * s * ((3 * rx) ^ ry);
    if (ry === 0) {
      if (rx === 1) [tx, ty] = [side - 1 - tx, side - 1 - ty];
      [tx, ty] = [ty, tx];
    }
  }
  const directory = [1, ...varint(id), 1, ...varint(tile.length), 1];
  const metadata = [...text.encode("{}")];
  const file = new Uint8Array(
    127 + directory.length + metadata.length + tile.length,
  );
  const view = new DataView(file.buffer);
  file.set(text.encode("PMTiles"));
  file[7] = 3;
  const sections = [directory, metadata, [], tile];
  let at = 127;
  for (const [i, section] of sections.entries()) {
    view.setBigUint64(8 + i * 16, BigInt(at), true);
    view.setBigUint64(16 + i * 16, BigInt(section.length), true);
    file.set(section, at);
    at += section.length;
  }
  for (const position of [72, 80, 88]) view.setBigUint64(position, 1n, true);
  // Clustered, nothing compressed, vector tiles.
  file.set([1, 1, 1, 1, ZOOM, ZOOM], 96);
  const edges = [-180, -85, 180, 85];
  for (const [i, edge] of edges.entries())
    view.setInt32(102 + i * 4, edge * 1e7, true);
  file[118] = ZOOM;
  view.setInt32(119, longitude * 1e7, true);
  view.setInt32(123, latitude * 1e7, true);
  return file;
}
