// An element that draws points and says what was touched.
import type { GeoJSONSource, Map as MapLibre } from "maplibre-gl";
import { boundsOf, EMPTY, open } from "./base";
import { covers } from "./streets";
import "./home";
import "./live";
import "./territory";
import "./weather";

type Point = {
  id: string;
  code: string;
  lat: number;
  lon: number;
  look: "free" | "assigned" | "selected" | "alert" | "unknown" | "dot";
};

/** A quadrant. Its note goes below its code. */
type Area = {
  id: string;
  code: string;
  note: string;
  look: "far" | "free" | "taken" | "chosen" | "good" | "warn" | "bad";
  label: [number, number];
  shape: number[][][];
};

class PointMap extends HTMLElement {
  #map?: MapLibre;
  #watcher?: ResizeObserver;
  #ready = false;
  #points: Point[] = [];
  #areas: Area[] = [];
  #goal = "";
  #framed = "";

  /** JSON, because the interface is written in Rust. */
  set points(json: string) {
    this.#points = JSON.parse(json);
    this.#draw();
  }

  set areas(json: string) {
    this.#areas = JSON.parse(json);
    this.#draw();
  }

  /** The area that has to be in sight. */
  set goal(id: string) {
    this.#goal = id;
    this.#draw();
  }

  async connectedCallback() {
    const opened = await open(
      this,
      { points: EMPTY, areas: EMPTY, labels: EMPTY },
      (color) => {
        const [ink, soft, surface, page, action, danger, good, warn, bad] = [
          "--ink",
          "--line",
          "--surface",
          "--hover",
          "--action",
          "--danger",
          "--good-ink",
          "--warn-ink",
          "--bad-ink",
        ].map(color) as [
          string,
          string,
          string,
          string,
          string,
          string,
          string,
          string,
          string,
        ];
        // An area can also wear how it is doing, not only whether it is chosen.
        const byLook = (otherwise: string) =>
          [
            "match",
            ["get", "look"],
            ["taken", "chosen"],
            action,
            "good",
            good,
            "warn",
            warn,
            "bad",
            bad,
            otherwise,
          ] as never;
        return [
          {
            id: "areas",
            type: "fill",
            source: "areas",
            paint: {
              "fill-color": byLook(ink),
              "fill-opacity": [
                "match",
                ["get", "look"],
                "chosen",
                0.3,
                ["good", "warn", "bad"],
                0.2,
                "taken",
                0.12,
                "free",
                0.06,
                0.02,
              ],
            },
          },
          {
            id: "edges",
            type: "line",
            source: "areas",
            layout: { "line-join": "round" },
            paint: {
              "line-color": byLook(ink),
              "line-opacity": ["match", ["get", "look"], "far", 0.4, 1],
              "line-width": [
                "match",
                ["get", "look"],
                "chosen",
                3,
                "far",
                1,
                2,
              ],
            },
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
                "dot",
                3.5,
                6,
              ],
              "circle-color": [
                "match",
                ["get", "look"],
                "selected",
                action,
                ["assigned", "dot"],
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
                ["selected", "alert", "dot"],
                surface,
                ink,
              ],
              "circle-stroke-width": ["match", ["get", "look"], "dot", 1, 2],
            },
          },
          {
            id: "codes",
            type: "symbol",
            source: "points",
            minzoom: 13,
            filter: ["!=", ["get", "look"], "dot"],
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
          {
            id: "labels",
            type: "symbol",
            source: "labels",
            layout: {
              "text-field": [
                "format",
                ["get", "code"],
                { "font-scale": 1.1 },
                ["get", "note"],
                { "font-scale": 0.9 },
              ],
              "text-size": 13,
              "symbol-sort-key": [
                "match",
                ["get", "look"],
                "chosen",
                0,
                "free",
                1,
                2,
              ],
            },
            paint: {
              "text-color": ink,
              "text-halo-color": page,
              "text-halo-width": 2,
            },
          },
        ];
      },
    );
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
      if (this.hasAttribute("areas")) {
        const [area] = map.queryRenderedFeatures([x, y], { layers: ["areas"] });
        if (area) this.#say(area.properties.id);
        return;
      }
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
    // A phone that turns, or a window that narrows, leaves the canvas at its old width and pushes the page
    // sideways until the map is told to measure itself again.
    this.#watcher = new ResizeObserver(() => map.resize());
    this.#watcher.observe(this);
    const touched = this.hasAttribute("areas") ? "areas" : "points";
    map.on("mouseenter", touched, () => {
      map.getCanvas().style.cursor = "pointer";
    });
    map.on("mouseleave", touched, () => {
      map.getCanvas().style.cursor = "";
    });
  }

  disconnectedCallback() {
    this.#watcher?.disconnect();
    this.#watcher = undefined;
    this.#map?.remove();
    this.#map = undefined;
    this.#ready = false;
  }

  /** A phone keeps its own copy of the streets, which can be older than its points. */
  async #check(places: number[][]) {
    if (!(await covers(places))) this.dispatchEvent(new Event("uncovered"));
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
    this.#map.getSource<GeoJSONSource>("areas")?.setData({
      type: "FeatureCollection",
      features: this.#areas.map(({ id, look, shape }) => ({
        type: "Feature",
        properties: { id, look },
        geometry: { type: "Polygon", coordinates: shape },
      })),
    });
    this.#map.getSource<GeoJSONSource>("labels")?.setData({
      type: "FeatureCollection",
      features: this.#areas.map(({ code, note, look, label }) => ({
        type: "Feature",
        properties: { code, look, note: note && `\n${note}` },
        geometry: { type: "Point", coordinates: label },
      })),
    });
    // Frames what there is when it changes, not when someone selects a point.
    const all = [...this.#areas, ...this.#points].map((thing) => thing.id);
    const frame = [this.#goal, ...all].join();
    if (frame === this.#framed) return;
    const isFirst = !this.#framed;
    this.#framed = frame;
    const focus = this.#areas.find((area) => area.id === this.#goal);
    const places = focus
      ? focus.shape.flat()
      : [
          ...this.#areas.flatMap((area) => area.shape.flat()),
          ...this.#points.map((p) => [p.lon, p.lat]),
        ];
    const bounds = boundsOf(places);
    if (!bounds) return;
    // What was touched is already in sight.
    const seen = this.#map.getBounds();
    if (focus && !isFirst && bounds.every((corner) => seen.contains(corner)))
      return;
    if (window.aedes) void this.#check(places);
    this.#map.fitBounds(bounds, {
      padding: 48,
      maxZoom: this.hasAttribute("close") ? 18 : 15,
      animate: false,
    });
  }
}

customElements.define("point-map", PointMap);
