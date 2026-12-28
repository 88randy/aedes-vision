// The only map code: an element that draws points and says what was touched.
import type {
  GeoJSONSource,
  LngLatBoundsLike,
  Map as MapLibre,
} from "maplibre-gl";

type Point = {
  id: string;
  code: string;
  lat: number;
  lon: number;
  look: "free" | "assigned" | "selected";
};

/** The library is large, so only screens with a map download it. */
async function library() {
  const maplibre = await import("maplibre-gl");
  maplibre.setWorkerUrl("/assets/map/maplibre-gl-worker.mjs");
  return maplibre;
}

class PointMap extends HTMLElement {
  #map?: MapLibre;
  #ready = false;
  #points: Point[] = [];
  #framed = "";

  /** JSON, because the interface is written in Rust. */
  set points(json: string) {
    this.#points = JSON.parse(json);
    this.#draw();
  }

  async connectedCallback() {
    const { Map, NavigationControl } = await library();
    if (!this.isConnected) return;
    const color = (name: string) =>
      getComputedStyle(this).getPropertyValue(name).trim();
    const [ink, surface, page, action] = [
      "--ink",
      "--surface",
      "--hover",
      "--action",
    ].map(color) as [string, string, string, string];
    try {
      this.#map = new Map({
        container: this,
        attributionControl: false,
        dragRotate: false,
        pitchWithRotate: false,
        center: [-102, 23.6],
        zoom: 4,
        locale: {
          "Map.Title": "Mapa",
          "NavigationControl.ZoomIn": "Acercar",
          "NavigationControl.ZoomOut": "Alejar",
        },
        style: {
          version: 8,
          sources: {
            points: {
              type: "geojson",
              data: { type: "FeatureCollection", features: [] },
            },
          },
          layers: [
            {
              id: "page",
              type: "background",
              paint: { "background-color": page },
            },
            {
              id: "points",
              type: "circle",
              source: "points",
              paint: {
                "circle-radius": ["match", ["get", "look"], "selected", 9, 6],
                "circle-color": [
                  "match",
                  ["get", "look"],
                  "selected",
                  action,
                  "assigned",
                  ink,
                  surface,
                ],
                "circle-stroke-color": [
                  "match",
                  ["get", "look"],
                  "selected",
                  surface,
                  ink,
                ],
                "circle-stroke-width": 2,
              },
            },
            {
              id: "codes",
              type: "symbol",
              source: "points",
              minzoom: 13,
              layout: {
                "text-field": ["get", "code"],
                "text-size": 12,
                "text-offset": [0, 1.2],
                "text-anchor": "top",
              },
              paint: {
                "text-color": ink,
                "text-halo-color": page,
                "text-halo-width": 2,
              },
            },
          ],
        },
      });
    } catch {
      // Without WebGL the list still does everything the map does.
      this.hidden = true;
      return;
    }
    const map = this.#map;
    map.touchZoomRotate.disableRotation();
    map.addControl(new NavigationControl({ showCompass: false }), "top-right");
    map.on("load", () => {
      this.#ready = true;
      this.#draw();
      this.dataset.ready = "";
    });
    map.on("click", (event) => {
      if (this.hasAttribute("place")) {
        this.#say(
          `${event.lngLat.lat.toFixed(6)},${event.lngLat.wrap().lng.toFixed(6)}`,
        );
        return;
      }
      const { x, y } = event.point;
      const near = map.queryRenderedFeatures(
        [
          [x - 12, y - 12],
          [x + 12, y + 12],
        ],
        { layers: ["points"] },
      );
      const id = near[0]?.properties.id;
      if (id) this.#say(id);
    });
    map.on("mouseenter", "points", () => {
      map.getCanvas().style.cursor = "pointer";
    });
    map.on("mouseleave", "points", () => {
      map.getCanvas().style.cursor = "";
    });
  }

  disconnectedCallback() {
    this.#map?.remove();
    this.#map = undefined;
    this.#ready = false;
  }

  #say(detail: string) {
    this.dispatchEvent(new CustomEvent("pick", { detail }));
  }

  #draw() {
    if (!this.#map || !this.#ready) return;
    this.#map.getSource<GeoJSONSource>("points")?.setData({
      type: "FeatureCollection",
      features: this.#points.map(({ lat, lon, ...properties }) => ({
        type: "Feature",
        properties,
        geometry: { type: "Point", coordinates: [lon, lat] },
      })),
    });
    // Frames the points when they change, not when someone selects one.
    const frame = this.#points.map((p) => p.id).join();
    if (frame === this.#framed || !this.#points.length) return;
    this.#framed = frame;
    const [lats, lons] = [
      this.#points.map((p) => p.lat),
      this.#points.map((p) => p.lon),
    ];
    const bounds: LngLatBoundsLike = [
      [Math.min(...lons), Math.min(...lats)],
      [Math.max(...lons), Math.max(...lats)],
    ];
    this.#map.fitBounds(bounds, { padding: 48, maxZoom: 15, animate: false });
  }
}

customElements.define("point-map", PointMap);
