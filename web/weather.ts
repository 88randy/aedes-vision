// An element that paints the weather over the map, softly from one corner of the grid to the next.
import type { GeoJSONSource, Map as MapLibre } from "maplibre-gl";
import { boundsOf, type Color, EMPTY, open } from "./base";
import { at, type Corner, field } from "./field";

type Scene = {
  layer: "temperature" | "rain" | "wind";
  /** Values of the first and the last color. */
  low: number;
  high: number;
  unit: string;
  corners: Corner[];
  points: { code: string; lat: number; lon: number; look: string }[];
};

const SHADES = { temperature: "--heat", rain: "--rain", wind: "--wind" };
/** Pixels between labels, and from the edge to the first one. */
const APART = 130;
const EDGE = 50;

class WeatherMap extends HTMLElement {
  #map?: MapLibre;
  #color?: Color;
  #ready = false;
  #scene?: Scene;
  #framed = "";

  /** JSON, because the interface is written in Rust. */
  set scene(json: string) {
    this.#scene = JSON.parse(json);
    this.#draw();
  }

  async connectedCallback() {
    const opened = await open(
      this,
      { points: EMPTY, labels: EMPTY },
      (color) => [
        {
          id: "points",
          type: "circle",
          source: "points",
          paint: {
            "circle-radius": ["match", ["get", "look"], "alert", 7, 5],
            "circle-color": [
              "match",
              ["get", "look"],
              "alert",
              color("--danger"),
              color("--surface"),
            ],
            "circle-stroke-color": [
              "match",
              ["get", "look"],
              "alert",
              color("--surface"),
              color("--ink"),
            ],
            "circle-stroke-width": 2,
          },
        },
        {
          id: "labels",
          type: "symbol",
          source: "labels",
          layout: {
            "icon-image": ["get", "icon"],
            "icon-rotate": ["get", "to"],
            "icon-allow-overlap": true,
            "text-allow-overlap": true,
            "text-field": ["get", "text"],
            "text-size": 13,
            "text-offset": [
              "case",
              ["has", "icon"],
              ["literal", [0, 1.6]],
              ["literal", [0, 0]],
            ],
          },
          paint: {
            "text-color": color("--ink"),
            "text-halo-color": color("--surface"),
            "text-halo-width": 2,
          },
        },
      ],
    );
    if (!opened) return;
    this.#map = opened.map;
    this.#color = opened.color;
    opened.map.on("load", () => {
      opened.map.addImage(
        "arrow",
        arrow(opened.color("--ink"), opened.color("--surface")),
        {
          pixelRatio: 2,
        },
      );
      this.#ready = true;
      this.#draw();
      this.dataset.ready = "";
    });
    opened.map.on("moveend", () => this.#label());
  }

  disconnectedCallback() {
    this.#map?.remove();
    this.#map = undefined;
    this.#ready = false;
  }

  #draw() {
    const [map, scene, color] = [this.#map, this.#scene, this.#color];
    if (!map || !scene || !color || !this.#ready) return;
    if (map.getLayer("field")) map.removeLayer("field");
    if (map.getSource("field")) map.removeSource("field");
    const shades: [string, string] = [
      color(`${SHADES[scene.layer]}-low`),
      color(`${SHADES[scene.layer]}-high`),
    ];
    const painted = field(scene.corners, scene.low, scene.high, shades);
    if (painted) {
      map.addSource("field", {
        type: "canvas",
        canvas: painted.canvas,
        coordinates: painted.coordinates,
        animate: false,
      });
      map.addLayer(
        {
          id: "field",
          type: "raster",
          source: "field",
          paint: { "raster-opacity": 0.65, "raster-fade-duration": 0 },
        },
        "points",
      );
    }
    map.getSource<GeoJSONSource>("points")?.setData({
      type: "FeatureCollection",
      features: scene.points.map(({ code, lat, lon, look }) => ({
        type: "Feature",
        properties: { code, look },
        geometry: { type: "Point", coordinates: [lon, lat] },
      })),
    });
    const places = scene.points.length ? scene.points : scene.corners;
    const bounds = boundsOf(places.map((p) => [p.lon, p.lat]));
    const frame = JSON.stringify(bounds);
    if (bounds && frame !== this.#framed) {
      this.#framed = frame;
      map.fitBounds(bounds, { padding: 72, maxZoom: 14, animate: false });
    }
    this.#label();
  }

  /** Always at the same distance on screen, whatever the zoom. */
  #label() {
    const [map, scene] = [this.#map, this.#scene];
    if (!map || !scene || !this.#ready) return;
    const places: [number, number][] = [];
    for (let y = EDGE; y < this.clientHeight - EDGE / 2; y += APART) {
      for (let x = EDGE; x < this.clientWidth - EDGE; x += APART) {
        const { lat, lng } = map.unproject([x, y]);
        places.push([lat, lng]);
      }
    }
    map.getSource<GeoJSONSource>("labels")?.setData({
      type: "FeatureCollection",
      features: at(scene.corners, places).map((found) => ({
        type: "Feature",
        properties: {
          text: `${Math.round(found.value)}${scene.unit}`,
          to: found.to,
          ...(scene.layer === "wind" && { icon: "arrow" }),
        },
        geometry: { type: "Point", coordinates: [found.lon, found.lat] },
      })),
    });
  }
}

/** Points up. The map turns it to where the wind goes. */
function arrow(ink: string, halo: string): ImageData {
  const size = 56;
  const canvas = new OffscreenCanvas(size, size);
  const pen = canvas.getContext("2d") as OffscreenCanvasRenderingContext2D;
  pen.lineCap = "round";
  pen.lineJoin = "round";
  const path = new Path2D("M28 48V10M16 22 28 10l12 12");
  for (const [color, width] of [
    [halo, 12],
    [ink, 6],
  ] as const) {
    pen.strokeStyle = color;
    pen.lineWidth = width;
    pen.stroke(path);
  }
  return pen.getImageData(0, 0, size, size);
}

customElements.define("weather-map", WeatherMap);
