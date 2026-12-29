// Streets under the points, from one file with an OpenStreetMap extract. It is optional:
// without it the points are drawn alone. The layers follow the Protomaps basemap, version 4.
import type {
  AddProtocolAction,
  LayerSpecification,
  VectorSourceSpecification,
} from "maplibre-gl";
import { FetchSource, PMTiles, Protocol, type Source } from "pmtiles";

const KEY = "streets";
const STREETS_ZOOM = 15;
/** Up to here the file has the whole world. */
const WORLD_ZOOM = 5;

/** On the phone the file is already inside, so it works without signal. */
const phone: Source = {
  getKey: () => KEY,
  async getBytes(offset, length) {
    return { data: await window.aedes.map(offset, length) };
  },
};

/**
 * Browsers sometimes answer part of a file with fewer bytes than it has. The map never asks
 * twice for a part, so that would leave a hole in the streets.
 */
export class WholeSource extends FetchSource {
  override async getBytes(...asked: Parameters<FetchSource["getBytes"]>) {
    const [offset, length] = asked;
    for (let tries = 1; ; tries++) {
      const part = await super.getBytes(...asked);
      // The first part may ask for more than a small file has.
      const isWhole = part.data.byteLength >= (offset ? length : 1);
      if (isWhole) return part;
      if (tries === 3) throw new Error("Part of the streets is missing");
    }
  }
}

let protocol: Protocol | undefined;

const open = () =>
  new PMTiles(
    window.aedes
      ? phone
      : new WholeSource(`${location.origin}/files/map.pmtiles`),
  );

/**
 * The file has streets only around the centers. Said this way, a sparse source draws the world
 * from farther away in the rest.
 */
export function orNotFound(load: AddProtocolAction): AddProtocolAction {
  return async (...asked) => {
    const answer = await load(...asked);
    if (answer.data instanceof Uint8Array && !answer.data.byteLength)
      throw Object.assign(new Error("No streets here"), { status: 404 });
    return answer;
  };
}

/** Where the streets are, or nothing when there is no file. */
export async function streets(
  addProtocol: (name: string, load: AddProtocolAction) => void,
): Promise<VectorSourceSpecification | undefined> {
  const file = open();
  try {
    const { minZoom } = await file.getHeader();
    if (!protocol) {
      protocol = new Protocol();
      addProtocol("pmtiles", orNotFound(protocol.tile));
    }
    protocol.add(file);
    return {
      type: "vector",
      tiles: [`pmtiles://${file.source.getKey()}/{z}/{x}/{y}`],
      minzoom: minZoom,
      // The streets can arrive while the map is open.
      maxzoom: STREETS_ZOOM,
      sparse: true,
      attribution: "© OpenStreetMap",
    };
  } catch {
    return undefined;
  }
}

/** Whether the file has the streets of all these places. */
export async function covers(places: number[][]): Promise<boolean> {
  try {
    const file = open();
    const { maxZoom } = await file.getHeader();
    if (maxZoom <= WORLD_ZOOM) return false;
    const side = 2 ** maxZoom;
    const tiles = new Set(
      places.map(([longitude = 0, latitude = 0]) => {
        const up = Math.asinh(Math.tan((latitude * Math.PI) / 180)) / Math.PI;
        const at = [(longitude + 180) / 360, (1 - up) / 2];
        return at.map((part) => Math.floor(part * side)).join();
      }),
    );
    for (const tile of tiles) {
      const [x = 0, y = 0] = tile.split(",").map(Number);
      if (!(await file.getZxy(maxZoom, x, y))) return false;
    }
    return true;
  } catch {
    return false;
  }
}

type Colors = Record<
  "street" | "water" | "park" | "building" | "text" | "page",
  string
>;

const wide = (small: number, large: number) =>
  ["interpolate", ["exponential", 1.6], ["zoom"], 10, small, 18, large] as [
    "interpolate",
    ["exponential", number],
    ["zoom"],
    number,
    number,
    number,
    number,
  ];

export function layers(color: Colors): LayerSpecification[] {
  const source = KEY;
  const road = (id: string, kinds: string[], small: number, large: number) =>
    ({
      id,
      source,
      type: "line",
      "source-layer": "roads",
      filter: ["in", ["get", "kind"], ["literal", kinds]],
      layout: { "line-cap": "round", "line-join": "round" },
      paint: { "line-color": color.street, "line-width": wide(small, large) },
    }) satisfies LayerSpecification;
  const label = {
    "text-color": color.text,
    "text-halo-color": color.page,
    "text-halo-width": 1.5,
  };
  return [
    {
      id: "borders",
      source,
      type: "line",
      "source-layer": "boundaries",
      filter: ["==", ["get", "kind"], "country"],
      maxzoom: 10,
      paint: { "line-color": color.text, "line-opacity": 0.5 },
    },
    {
      id: "parks",
      source,
      type: "fill",
      "source-layer": "landuse",
      filter: [
        "in",
        ["get", "kind"],
        [
          "literal",
          ["park", "nature_reserve", "forest", "wood", "golf_course", "grass"],
        ],
      ],
      paint: { "fill-color": color.park },
    },
    {
      id: "water",
      source,
      type: "fill",
      "source-layer": "water",
      filter: ["==", ["geometry-type"], "Polygon"],
      paint: { "fill-color": color.water },
    },
    {
      id: "rivers",
      source,
      type: "line",
      "source-layer": "water",
      filter: ["==", ["geometry-type"], "LineString"],
      paint: { "line-color": color.water, "line-width": wide(1, 8) },
    },
    {
      id: "buildings",
      source,
      type: "fill",
      "source-layer": "buildings",
      minzoom: 15,
      paint: { "fill-color": color.building },
    },
    road("paths", ["path", "other"], 0.2, 5),
    road("streets", ["minor_road"], 0.5, 18),
    road("avenues", ["major_road"], 1.5, 26),
    road("highways", ["highway"], 2.5, 32),
    {
      id: "street-names",
      source,
      type: "symbol",
      "source-layer": "roads",
      minzoom: 14,
      filter: ["has", "name"],
      layout: {
        "symbol-placement": "line",
        "text-field": ["get", "name"],
        "text-size": 12,
      },
      paint: label,
    },
    {
      id: "places",
      source,
      type: "symbol",
      "source-layer": "places",
      filter: [
        "in",
        ["get", "kind"],
        ["literal", ["locality", "neighbourhood", "macrohood"]],
      ],
      layout: { "text-field": ["get", "name"], "text-size": 13 },
      paint: label,
    },
  ];
}
