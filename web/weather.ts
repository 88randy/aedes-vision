// An element that covers the map with the weather, and turns one day into the next.
import type {
  CanvasSource,
  GeoJSONSource,
  Map as MapLibre,
  StyleImageMetadata,
} from "maplibre-gl";
import { boundsOf, EMPTY, open } from "./base";
import {
  between,
  type Frame,
  type Grid,
  Lattice,
  type Moment,
  moment,
  PIXELS,
  paint,
  ramp,
  type Stop,
} from "./field";
import { Wind } from "./wind";

type Scene = Grid & {
  layer: "temperature" | "rain" | "wind";
  unit: string;
  /** From what is stored to what is read: times this, plus that, with so many decimals. */
  scale: number;
  offset: number;
  decimals: number;
  stops: Stop[];
  /** The whole week first, and then its days. */
  frames: Frame[];
  points: { code: string; lat: number; lon: number; look: string }[];
};

/** Pixels between labels. */
const APART = 190;
/** Pixels that a label takes, with some air. */
const LABEL = { width: 60, height: 40 };
/** Where a label can go when its place is taken. */
const NEAR = [0, 44, -44, 88, -88];
/** Milliseconds from one day to the next. */
const CHANGE = 900;

class WeatherMap extends HTMLElement {
  #map?: MapLibre;
  #wind?: Wind;
  #ready = false;
  #scene?: Scene;
  #shown = 0;
  #lattice?: Lattice;
  /** What is on the screen, which can be between two days. */
  #now?: Moment;
  #canvas = document.createElement("canvas");
  #turn = 0;
  #framed = "";

  /** JSON, because the interface is written in Rust. */
  set scene(json: string) {
    this.#scene = JSON.parse(json);
    this.#draw();
  }

  /** Which frame of the scene. */
  set shown(value: number) {
    if (value === this.#shown) return;
    this.#shown = value;
    this.#change();
  }

  async connectedCallback() {
    const opened = await open(
      this,
      { points: EMPTY, labels: EMPTY },
      (color) => [
        {
          id: "shadows",
          type: "circle",
          source: "points",
          paint: {
            "circle-radius": 13,
            "circle-blur": 1,
            "circle-color": "#0b1524",
            "circle-opacity": 0.45,
            "circle-translate": [0, 1],
          },
        },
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
              color("--trap"),
              "unknown",
              "#7a8490",
              "#ffffff",
            ],
            "circle-stroke-color": [
              "match",
              ["get", "look"],
              "free",
              "#20252d",
              "#ffffff",
            ],
            "circle-stroke-width": 2,
          },
        },
        {
          id: "labels",
          type: "symbol",
          source: "labels",
          layout: {
            "icon-image": "pill",
            "icon-text-fit": "both",
            "icon-allow-overlap": true,
            "text-allow-overlap": true,
            "text-field": ["get", "text"],
            "text-size": 15,
          },
          paint: { "text-color": "#14181f" },
        },
      ],
    );
    if (!opened) return;
    const { map } = opened;
    this.#map = map;
    map.on("load", () => {
      quiet(map);
      map.addImage("pill", ...pill());
      this.#wind = new Wind(map);
      this.#ready = true;
      this.#draw();
      this.dataset.ready = "";
    });
    map.on("moveend", () => this.#label());
  }

  disconnectedCallback() {
    cancelAnimationFrame(this.#turn);
    this.#wind?.stop();
    this.#map?.remove();
    this.#map = undefined;
    this.#ready = false;
  }

  #draw() {
    const [map, scene] = [this.#map, this.#scene];
    if (!map || !scene || !this.#ready) return;
    const lattice = new Lattice(scene);
    if (lattice.rows < 2 || lattice.columns < 2) return;
    this.#lattice = lattice;
    this.#cover(map, lattice);
    map.getSource<GeoJSONSource>("points")?.setData({
      type: "FeatureCollection",
      features: scene.points.map(({ code, lat, lon, look }) => ({
        type: "Feature",
        properties: { code, look },
        geometry: { type: "Point", coordinates: [lon, lat] },
      })),
    });
    this.#frame(map, scene, lattice);
    cancelAnimationFrame(this.#turn);
    const frame = scene.frames[this.#shown] ?? scene.frames[0];
    if (frame) this.#show(moment(lattice, frame));
    this.#label();
  }

  #style(name: string) {
    return getComputedStyle(this).getPropertyValue(name).trim();
  }

  /** A picture over the land and under the streets and their names. */
  #cover(map: MapLibre, lattice: Lattice) {
    if (map.getLayer("field")) map.removeLayer("field");
    if (map.getSource("field")) map.removeSource("field");
    this.#canvas.width = (lattice.columns - 1) * PIXELS;
    this.#canvas.height = (lattice.rows - 1) * PIXELS;
    const [west, south, east, north] = lattice.bounds;
    map.addSource("field", {
      type: "canvas",
      canvas: this.#canvas,
      coordinates: [
        [west, north],
        [east, north],
        [east, south],
        [west, south],
      ],
      animate: false,
    });
    map.addLayer(
      {
        id: "field",
        type: "raster",
        source: "field",
        paint: {
          "raster-opacity": Number(this.#style("--cover")),
          "raster-fade-duration": 0,
        },
      },
      map.getLayer("paths") ? "paths" : "shadows",
    );
  }

  /** The points fill the map, and nobody can leave the weather that is known. */
  #frame(map: MapLibre, scene: Scene, lattice: Lattice) {
    const bounds =
      boundsOf(scene.points.map((p) => [p.lon, p.lat])) ?? lattice.bounds;
    const frame = JSON.stringify([bounds, lattice.bounds]);
    if (frame === this.#framed) return;
    this.#framed = frame;
    map.setMaxBounds(lattice.bounds);
    // Room for the controls that are over the map.
    map.fitBounds(bounds, {
      padding: { top: 84, left: 92, right: 56, bottom: 128 },
      maxZoom: 12.5,
      animate: false,
    });
  }

  #change() {
    const [scene, lattice, from] = [this.#scene, this.#lattice, this.#now];
    const frame = scene?.frames[this.#shown];
    if (!this.#ready || !lattice || !frame || !from) return;
    const to = moment(lattice, frame);
    cancelAnimationFrame(this.#turn);
    const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const start = performance.now();
    const turn = (time: number) => {
      const t = isStill ? 1 : Math.min(Math.max(time - start, 0) / CHANGE, 1);
      this.#show(t === 1 ? to : between(from, to, t * t * (3 - 2 * t)));
      if (t < 1) this.#turn = requestAnimationFrame(turn);
      else this.#label();
    };
    this.#turn = requestAnimationFrame(turn);
  }

  #show(now: Moment) {
    const [map, scene, lattice] = [this.#map, this.#scene, this.#lattice];
    if (!map || !scene || !lattice) return;
    this.#now = now;
    paint(this.#canvas, lattice, now.values, ramp(scene.stops));
    const source = map.getSource<CanvasSource>("field");
    // It sends the picture to the graphics card only once.
    source?.play();
    source?.pause();
    this.#wind?.show(lattice, scene.layer === "wind" ? now : undefined);
  }

  /** Always at the same distance on screen, whatever the zoom. */
  #label() {
    const [map, scene, lattice] = [this.#map, this.#scene, this.#lattice];
    const now = this.#now;
    if (!map || !scene || !lattice || !now) return;
    const { clientWidth: width, clientHeight: height } = this;
    const lines = (size: number) => {
      const count = Math.max(Math.round(size / APART), 1);
      return Array.from(
        { length: count },
        (_, i) => (size * (i + 0.5)) / count,
      );
    };
    const isFree = this.#free(map, scene);
    const labels = lines(height).flatMap((middle, row) =>
      lines(width).flatMap((center) => {
        // Rows are not aligned, so they do not look like a table.
        const x = center + (row % 2 ? 36 : -36);
        const y = NEAR.map((away) => middle + away).find((y) => isFree(x, y));
        if (y === undefined) return [];
        const { lat, lng } = map.unproject([x, y]);
        const place = lattice.find(lat, lng);
        if (lattice.sure(...place) < 0.9) return [];
        const read = lattice.at(now.values, ...place);
        const known = scene.layer === "temperature" ? read : Math.max(read, 0);
        const value = known * scene.scale + scene.offset;
        // Without the sum, a small negative number is written as -0.
        const rounded = Number(value.toFixed(scene.decimals)) + 0;
        const text = `${rounded.toLocaleString(document.documentElement.lang)}${scene.unit}`;
        return [{ text, at: [lng, lat] }];
      }),
    );
    map.getSource<GeoJSONSource>("labels")?.setData({
      type: "FeatureCollection",
      features: labels.map(({ text, at }) => ({
        type: "Feature",
        properties: { text },
        geometry: { type: "Point", coordinates: at },
      })),
    });
  }

  /** Whether a label would be out of the controls, the points and the edges. */
  #free(map: MapLibre, scene: Scene) {
    const { left, top } = this.getBoundingClientRect();
    const controls = [
      ...(this.parentElement?.querySelectorAll(
        ".glass, .maplibregl-ctrl-group",
      ) ?? []),
    ].map((control) => control.getBoundingClientRect());
    const points = scene.points.map((p) => map.project([p.lon, p.lat]));
    const [wide, tall] = [LABEL.width / 2, LABEL.height / 2];
    return (x: number, y: number) =>
      x > wide &&
      y > tall &&
      x < this.clientWidth - wide &&
      y < this.clientHeight - tall &&
      points.every(
        (p) => Math.abs(p.x - x) > wide + 4 || Math.abs(p.y - y) > tall + 4,
      ) &&
      controls.every(
        (c) =>
          x + wide < c.left - left ||
          x - wide > c.right - left ||
          y + tall < c.top - top ||
          y - tall > c.bottom - top,
      );
  }
}

/** The weather is what matters, so only the main streets and some names are left. */
function quiet(map: MapLibre) {
  if (!map.getLayer("paths")) return;
  map.setLayerZoomRange("paths", 15, 24);
  map.setLayerZoomRange("streets", 13.5, 24);
  map.setPaintProperty("avenues", "line-opacity", [
    "interpolate",
    ["linear"],
    ["zoom"],
    11,
    0.25,
    14,
    1,
  ]);
  map.setLayoutProperty("places", "text-padding", 28);
}

/** A white capsule that grows with its text. */
function pill(): [ImageData, Partial<StyleImageMetadata>] {
  const [width, height, edge] = [104, 72, 8];
  const canvas = new OffscreenCanvas(width, height);
  const pen = canvas.getContext("2d") as OffscreenCanvasRenderingContext2D;
  pen.shadowColor = "rgb(11 21 36 / 0.35)";
  pen.shadowBlur = 8;
  pen.shadowOffsetY = 2;
  pen.fillStyle = "rgb(255 255 255 / 0.94)";
  pen.beginPath();
  pen.roundRect(edge, edge, width - edge * 2, height - edge * 2, 28);
  pen.fill();
  return [
    pen.getImageData(0, 0, width, height),
    {
      pixelRatio: 2,
      stretchX: [[48, 56]],
      stretchY: [[35, 37]],
      content: [30, 18, 74, 54],
    },
  ];
}

customElements.define("weather-map", WeatherMap);
