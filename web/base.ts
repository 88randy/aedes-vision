// The map every screen starts from: streets when there are, zoom buttons and nothing else.
import type {
  GeoJSONSourceSpecification,
  LayerSpecification,
  Map as MapLibre,
  SourceSpecification,
  VectorTileSource,
} from "maplibre-gl";
import { layers, streets } from "./streets";
import { say } from "./words";

export type Library = typeof import("maplibre-gl");
export type Color = (name: string) => string;

export const EMPTY: GeoJSONSourceSpecification = {
  type: "geojson",
  data: { type: "FeatureCollection", features: [] },
};

/** Nothing when the element is gone or the computer cannot draw maps. */
export async function open(
  host: HTMLElement,
  sources: Record<string, SourceSpecification>,
  own: (color: Color) => LayerSpecification[],
): Promise<{ map: MapLibre; library: Library; color: Color } | undefined> {
  // The library is large, so only screens with a map download it.
  const library = await import("maplibre-gl");
  library.setWorkerUrl("/assets/map/maplibre-gl-worker.mjs");
  const base = await streets(library.addProtocol);
  if (!host.isConnected) return;
  const color: Color = (name) =>
    getComputedStyle(host).getPropertyValue(name).trim();
  const below = () =>
    layers({
      street: color("--surface"),
      water: color("--water"),
      park: color("--park"),
      building: color("--building"),
      text: color("--ink-soft"),
      page: color("--hover"),
    });
  let map: MapLibre;
  try {
    map = new library.Map({
      container: host,
      attributionControl: base ? { compact: false } : false,
      dragRotate: false,
      pitchWithRotate: false,
      ...home(host),
      locale: {
        "Map.Title": say("Mapa", "Map"),
        "GeolocateControl.FindMyLocation": say(
          "Ir a donde estoy",
          "Go to where I am",
        ),
        "GeolocateControl.LocationNotAvailable": say(
          "Ubicación no disponible",
          "Location not available",
        ),
        "NavigationControl.ZoomIn": say("Acercar", "Zoom in"),
        "NavigationControl.ZoomOut": say("Alejar", "Zoom out"),
      },
      style: {
        version: 8,
        sources: { ...(base && { streets: base }), ...sources },
        layers: [
          {
            id: "page",
            type: "background",
            paint: { "background-color": color("--hover") },
          },
          ...(base ? below() : []),
          ...own(color),
        ],
      },
    });
  } catch {
    // Without WebGL the lists still do what the map does.
    host.hidden = true;
    host.dispatchEvent(new CustomEvent("unavailable"));
    return;
  }
  map.touchZoomRotate.disableRotation();
  // The server has other streets now.
  const again = async () => {
    const found = await streets(library.addProtocol);
    if (!found?.tiles || !host.isConnected) return;
    const known = map.getSource<VectorTileSource>("streets");
    if (known) return known.setTiles(found.tiles);
    map.addSource("streets", found);
    const above = map.getStyle().layers[1]?.id;
    for (const layer of below()) map.addLayer(layer, above);
    map.addControl(new library.AttributionControl({ compact: false }));
  };
  window.addEventListener("streets", again);
  map.on("remove", () => window.removeEventListener("streets", again));
  // The page changed to light or to dark: the same layers, with the colours of now.
  const repaint = () => {
    if (!host.isConnected) return;
    host.dataset.painted = color("--dark") === "1" ? "dark" : "light";
    if (map.getLayer("page")) {
      map.setPaintProperty("page", "background-color", color("--hover"));
    }
    const again = [...(map.getSource("streets") ? below() : []), ...own(color)];
    for (const layer of again) {
      if (!map.getLayer(layer.id)) continue;
      const paint = (("paint" in layer && layer.paint) || {}) as Record<
        string,
        unknown
      >;
      for (const [name, value] of Object.entries(paint)) {
        map.setPaintProperty(layer.id, name as never, value as never);
      }
    }
  };
  map.on("load", repaint);
  repaint();
  // Either the person chose a theme, or the computer changed on its own.
  const system = matchMedia("(prefers-color-scheme: dark)");
  const watch = new MutationObserver(repaint);
  watch.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
  system.addEventListener("change", repaint);
  map.on("remove", () => {
    watch.disconnect();
    system.removeEventListener("change", repaint);
  });
  map.addControl(
    new library.NavigationControl({ showCompass: false }),
    "top-right",
  );
  return { map, library, color };
}

/** Where a map opens while it has nothing to show: its own place, the one of the center or the country. */
export function home(host: HTMLElement) {
  const place = host.dataset.home ?? document.documentElement.dataset.home;
  const [lon = 0, lat = 0, zoom = 1] = (place ?? "").split(",").map(Number);
  return { center: [lon, lat] as [number, number], zoom };
}

/** The lowest and highest corner of some places. */
export function boundsOf(
  places: number[][],
): [[number, number], [number, number]] | undefined {
  if (!places.length) return;
  let [west, south, east, north] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x = 0, y = 0] of places) {
    west = Math.min(west, x);
    south = Math.min(south, y);
    east = Math.max(east, x);
    north = Math.max(north, y);
  }
  return [
    [west, south],
    [east, north],
  ];
}
