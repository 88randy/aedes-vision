// An element that draws points and says what was touched.
import type { GeoJSONSource, Map as MapLibre } from "maplibre-gl";
import { boundsOf, EMPTY, open } from "./base";
import "./territory";

type Point = {
  id: string;
  code: string;
  lat: number;
  lon: number;
  look: "free" | "assigned" | "selected" | "alert" | "unknown";
};

class PointMap extends HTMLElement {
  #map?: MapLibre;
  #ready = false;
  #points: Point[] = [];
  #line: [lat: number, lon: number][] = [];
  #framed = " 0";

  /** JSON, because the interface is written in Rust. */
  set points(json: string) {
    this.#points = JSON.parse(json);
    this.#draw();
  }

  set line(json: string) {
    this.#line = JSON.parse(json);
    this.#draw();
  }

  async connectedCallback() {
    const opened = await open(this, { points: EMPTY, line: EMPTY }, (color) => {
      const [ink, soft, surface, page, action, danger] = [
        "--ink",
        "--line",
        "--surface",
        "--hover",
        "--action",
        "--danger",
      ].map(color) as [string, string, string, string, string, string];
      return [
        {
          id: "line",
          type: "line",
          source: "line",
          layout: { "line-cap": "round", "line-join": "round" },
          paint: { "line-color": action, "line-width": 3 },
        },
        {
          id: "points",
          type: "circle",
          source: "points",
          paint: {
            "circle-radius": [
              "match",
              ["get", "look"],
              "selected",
              9,
              "alert",
              8,
              6,
            ],
            "circle-color": [
              "match",
              ["get", "look"],
              "selected",
              action,
              "assigned",
              ink,
              "alert",
              danger,
              "unknown",
              soft,
              surface,
            ],
            "circle-stroke-color": [
              "match",
              ["get", "look"],
              ["selected", "alert"],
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
      ];
    });
    if (!opened) return;
    const { map } = opened;
    this.#map = map;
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
    this.#map.getSource<GeoJSONSource>("line")?.setData({
      type: "Feature",
      properties: {},
      geometry: {
        type: "LineString",
        coordinates: this.#line.map(([lat, lon]) => [lon, lat]),
      },
    });
    const places = [
      ...this.#points.map((p) => [p.lat, p.lon] as const),
      ...this.#line,
    ];
    // Frames the points when they change, not when someone selects one.
    const frame = `${this.#points.map((p) => p.id).join()} ${this.#line.length}`;
    if (frame === this.#framed || !places.length) return;
    this.#framed = frame;
    const bounds = boundsOf(places.map(([lat, lon]) => [lon, lat]));
    if (!bounds) return;
    this.#map.fitBounds(bounds, { padding: 48, maxZoom: 15, animate: false });
  }
}

customElements.define("point-map", PointMap);
