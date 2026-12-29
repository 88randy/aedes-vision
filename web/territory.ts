// The map where quadrants, blocks and points are drawn. It only draws and measures:
// the draft, its rules and its history live in the interface, which is written in Rust.
import type {
  ExpressionSpecification,
  GeoJSONSource,
  LayerSpecification,
  Map as MapLibre,
  Marker,
} from "maplibre-gl";
import type { GeoJSONStoreFeatures, HexColor, TerraDraw } from "terra-draw";
import { boundsOf, type Color, EMPTY, type Library, open } from "./base";
import { area, length, sides, surface } from "./measure";
import { say } from "./words";

type Kind = "quadrant" | "block" | "sampling" | "release";
type Tool = Kind | "select" | "measure";
type Place = { area: number[][][] } | { spot: number[] };
type Thing = {
  id: string;
  kind: Kind;
  code: string;
  place: Place;
  /** Belongs to a center other than the first. */
  dashed: boolean;
  label: number[];
};

const MODES: Record<Tool, string> = {
  select: "select",
  quadrant: "polygon",
  block: "block",
  sampling: "point",
  release: "point",
  measure: "ruler",
};
/** More sides than this would hide the map under numbers. */
const MAX_LABELS = 60;

const round = (position: number[]) =>
  position.slice(0, 2).map((n) => Math.round(n * 1e6) / 1e6);
const isArea = (place: Place) => "area" in place;
const corners = (place: Place) =>
  "area" in place ? place.area.flat() : [place.spot];

function geometryOf(place: Place): GeoJSONStoreFeatures["geometry"] {
  return "area" in place
    ? { type: "Polygon", coordinates: place.area }
    : { type: "Point", coordinates: place.spot };
}

function placeOf({ geometry }: GeoJSONStoreFeatures): Place | undefined {
  if (geometry.type === "Polygon")
    return { area: geometry.coordinates.map((ring) => ring.map(round)) };
  if (geometry.type === "Point") return { spot: round(geometry.coordinates) };
}

function savedLayers(color: Color): LayerSpecification[] {
  const [first, second, block, release, white] = [
    "--map-first",
    "--map-second",
    "--map-block",
    "--map-release",
    "--surface",
  ].map(color) as [string, string, string, string, string];
  const kind = (name: Kind): ExpressionSpecification => [
    "==",
    ["get", "kind"],
    name,
  ];
  const quadrant = (dashed: boolean): LayerSpecification => ({
    id: `quadrant-${dashed ? "dashed" : "solid"}`,
    type: "line",
    source: "areas",
    filter: ["all", kind("quadrant"), ["==", ["get", "dashed"], dashed]],
    paint: {
      "line-color": dashed ? second : first,
      "line-width": [
        "case",
        ["boolean", ["feature-state", "over"], false],
        4,
        2,
      ],
      ...(dashed && { "line-dasharray": [3, 2] }),
    },
  });
  return [
    {
      id: "quadrant",
      type: "fill",
      source: "areas",
      filter: kind("quadrant"),
      paint: {
        "fill-color": ["case", ["get", "dashed"], second, first],
        "fill-opacity": [
          "case",
          ["boolean", ["feature-state", "over"], false],
          0.24,
          0.12,
        ],
      },
    },
    quadrant(false),
    quadrant(true),
    // The line is thin, so a wider one that is not seen receives the clicks.
    {
      id: "block",
      type: "line",
      source: "areas",
      filter: kind("block"),
      paint: { "line-color": white, "line-opacity": 0, "line-width": 12 },
    },
    {
      id: "block-line",
      type: "line",
      source: "areas",
      filter: kind("block"),
      paint: {
        "line-color": block,
        "line-width": [
          "case",
          ["boolean", ["feature-state", "over"], false],
          3,
          1.5,
        ],
        "line-dasharray": [2, 2],
      },
    },
    {
      id: "sampling",
      type: "circle",
      source: "spots",
      filter: kind("sampling"),
      paint: {
        "circle-color": first,
        "circle-radius": [
          "case",
          ["boolean", ["feature-state", "over"], false],
          9,
          6,
        ],
        "circle-stroke-color": white,
        "circle-stroke-width": 2,
      },
    },
    {
      id: "release",
      type: "circle",
      source: "spots",
      filter: kind("release"),
      paint: {
        "circle-color": white,
        "circle-radius": [
          "case",
          ["boolean", ["feature-state", "over"], false],
          9,
          6,
        ],
        "circle-stroke-color": release,
        "circle-stroke-width": 4,
      },
    },
  ];
}

/** The background of a name: a rounded box that stretches with the text. */
function box(color: Color) {
  const [size, radius] = [40, 12];
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = size;
  const pen = canvas.getContext("2d");
  if (!pen) return;
  pen.beginPath();
  pen.roundRect(1, 1, size - 2, size - 2, radius);
  pen.fillStyle = color("--surface");
  pen.fill();
  pen.strokeStyle = color("--line");
  pen.stroke();
  return pen.getImageData(0, 0, size, size);
}

async function drawing(map: MapLibre, color: Color): Promise<TerraDraw> {
  const [draw, { TerraDrawMapLibreGLAdapter }] = await Promise.all([
    import("terra-draw"),
    import("terra-draw-maplibre-gl-adapter"),
  ]);
  const hex = (name: string) => color(name) as HexColor;
  const [first, block, white] = [
    hex("--map-first"),
    hex("--map-block"),
    hex("--surface"),
  ];
  const polygon = (line: HexColor, opacity: number, width: number) => ({
    fillColor: line,
    fillOpacity: opacity,
    outlineColor: line,
    outlineWidth: width,
    closingPointColor: white,
    closingPointOutlineColor: line,
    closingPointWidth: 7,
    closingPointOutlineWidth: 2,
    coordinatePointColor: white,
    coordinatePointOutlineColor: line,
    coordinatePointWidth: 7,
    coordinatePointOutlineWidth: 2,
  });
  const corner = { draggable: true, midpoints: true, deletable: true };
  const flags = { feature: { draggable: true, coordinates: corner } };
  return new draw.TerraDraw({
    adapter: new TerraDrawMapLibreGLAdapter({ map }),
    modes: [
      new draw.TerraDrawPolygonMode({
        showCoordinatePoints: true,
        styles: polygon(first, 0.18, 3),
      }),
      new draw.TerraDrawPolygonMode({
        modeName: "block",
        showCoordinatePoints: true,
        styles: polygon(block, 0.06, 1.5),
      }),
      new draw.TerraDrawPointMode({
        styles: {
          pointColor: ({ properties }) =>
            properties.kind === "release" ? white : first,
          pointWidth: 8,
          pointOutlineColor: ({ properties }) =>
            properties.kind === "release" ? hex("--map-release") : white,
          pointOutlineWidth: ({ properties }) =>
            properties.kind === "release" ? 5 : 2,
        },
      }),
      new draw.TerraDrawLineStringMode({
        modeName: "ruler",
        // Escape clears every line, not only the one being drawn, so the interface decides.
        keyEvents: { cancel: null, finish: "Enter" },
        showCoordinatePoints: true,
        styles: {
          lineStringColor: block,
          lineStringWidth: 1.5,
          lineStringDash: [1, 2],
          coordinatePointColor: white,
          coordinatePointOutlineColor: block,
          coordinatePointWidth: 4,
          coordinatePointOutlineWidth: 1,
          closingPointColor: white,
          closingPointOutlineColor: block,
          closingPointWidth: 4,
          closingPointOutlineWidth: 1,
        },
      }),
      new draw.TerraDrawSelectMode({
        keyEvents: {
          deselect: "Escape",
          delete: null,
          rotate: null,
          scale: null,
        },
        flags: {
          polygon: flags,
          block: flags,
          point: { feature: { draggable: true } },
        },
        styles: {
          selectedPolygonColor: first,
          selectedPolygonOutlineColor: first,
          selectedPolygonOutlineWidth: 4,
          selectedPolygonFillOpacity: 0.18,
          selectionPointColor: white,
          selectionPointOutlineColor: first,
          selectionPointWidth: 7,
          selectionPointOutlineWidth: 2,
          midPointColor: hex("--hover"),
          midPointOutlineColor: first,
          midPointWidth: 5,
          midPointOutlineWidth: 1,
          selectedPointColor: hex("--map-second"),
          selectedPointWidth: 9,
          selectedPointOutlineColor: white,
          selectedPointOutlineWidth: 2,
        },
      }),
    ],
    undoRedo: { modeLevel: new draw.TerraDrawModeUndoRedo() },
  });
}

class TerritoryMap extends HTMLElement {
  #map?: MapLibre;
  #library?: Library;
  #draw?: TerraDraw;
  #saved: Thing[] = [];
  #draft: Thing[] = [];
  #tool: Tool = "select";
  #selected = "";
  #corners = 0;
  #labels: Marker[] = [];
  #card = document.createElement("div");
  #frame = 0;
  #over?: { source: string; id: string };
  #framed = false;
  /** While the interface moves the selection, the events it causes are not news. */
  #quiet = false;

  set saved(json: string) {
    this.#saved = JSON.parse(json);
    this.#paint();
    if (!this.#framed && this.#draw) this.fit();
  }

  set draft(json: string) {
    this.#draft = JSON.parse(json);
    this.#sync();
    this.#paint();
    this.#select();
    this.#measure();
  }

  set tool(tool: Tool) {
    if (tool === this.#tool) return;
    this.#tool = tool;
    this.#start();
    this.#select();
  }

  set selected(id: string) {
    if (id === this.#selected) return;
    this.#selected = id;
    this.#select();
  }

  async connectedCallback() {
    const opened = await open(
      this,
      {
        areas: { ...EMPTY, promoteId: "id" },
        spots: { ...EMPTY, promoteId: "id" },
        names: EMPTY,
      },
      savedLayers,
    );
    if (!opened) return;
    const { map, library, color } = opened;
    this.#map = map;
    this.#library = library;
    this.#card.className = "measures";
    this.#card.hidden = true;
    this.append(this.#card);
    const [draw] = await Promise.all([
      drawing(map, color),
      new Promise((done) => map.once("load", done)),
    ]);
    if (!this.isConnected) return;
    const image = box(color);
    if (image)
      map.addImage("box", image, {
        pixelRatio: 2,
        stretchX: [[14, 26]],
        stretchY: [[14, 26]],
        content: [10, 6, 30, 34],
      });
    draw.start();
    this.#dash(map);
    // Added now to be over what is being drawn.
    map.addLayer({
      id: "names",
      type: "symbol",
      source: "names",
      minzoom: 13,
      layout: {
        "text-field": ["get", "code"],
        "text-size": 12,
        "text-anchor": "bottom",
        "text-offset": [
          "case",
          ["get", "is_area"],
          ["literal", [0, 0]],
          ["literal", [0, -1]],
        ],
        "icon-image": "box",
        "icon-text-fit": "both",
      },
      paint: { "text-color": color("--ink") },
    });
    this.#draw = draw;
    this.#listen(map, draw);
    this.#sync();
    this.#paint();
    this.fit();
    this.#start();
    this.#select();
    this.dataset.ready = "";
  }

  disconnectedCallback() {
    cancelAnimationFrame(this.#frame);
    if (this.#draw?.enabled) this.#draw.stop();
    this.#draw = undefined;
    this.#map?.remove();
    this.#map = undefined;
  }

  // What the interface asks for.

  finish() {
    const canvas = this.#map?.getCanvas();
    // With the map focused, the key already arrived there.
    if (canvas && document.activeElement !== canvas)
      canvas.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter" }));
  }

  /** Forgets what is being drawn. With the ruler, says whether there was something to clear. */
  cancel(): boolean {
    const lines = this.#ruler().length > 0;
    this.#start();
    return lines;
  }

  back() {
    if (this.#draw?.canUndo()) this.#draw.undo();
  }

  forward() {
    if (this.#draw?.canRedo()) this.#draw.redo();
  }

  /** Frames one thing, or everything there is. */
  fit(id?: string) {
    const things = [...this.#saved, ...this.#draft];
    const places = things
      .filter((thing) => !id || thing.id === id)
      .flatMap((thing) => corners(thing.place));
    const bounds = boundsOf(places);
    if (!bounds) return;
    this.#map?.fitBounds(bounds, {
      padding: 56,
      maxZoom: 18,
      duration: this.#framed ? 400 : 0,
    });
    this.#framed = true;
  }

  #say(detail: object) {
    this.dispatchEvent(
      new CustomEvent("territory", { detail: JSON.stringify(detail) }),
    );
  }

  #start() {
    if (!this.#draw) return;
    // Leaving a mode drops what it left unfinished.
    this.#draw.setMode("static");
    const lines = this.#ruler().flatMap(({ id }) => (id ? [id] : []));
    if (lines.length) this.#draw.removeFeatures(lines);
    this.#draw.setMode(MODES[this.#tool]);
    this.#count();
    this.#measure();
  }

  #ruler() {
    const all = this.#draw?.getSnapshot() ?? [];
    return all.filter(
      ({ geometry, properties }) =>
        properties.mode === "ruler" && geometry.type === "LineString",
    );
  }

  #select() {
    const draw = this.#draw;
    if (!draw || this.#tool !== "select") return;
    const now = draw.getSnapshot().find((f) => f.properties.selected)?.id;
    if (now === this.#selected) return;
    const wanted = this.#selected;
    this.#quiet = true;
    if (now) draw.deselectFeature(now);
    if (wanted && draw.hasFeature(wanted)) draw.selectFeature(wanted);
    this.#quiet = false;
    this.#measure();
  }

  /** Makes what is drawn match the draft, after undoing or loading something. */
  #sync() {
    const draw = this.#draw;
    if (!draw) return;
    const drawn = new Map(
      draw
        .getSnapshot()
        .filter((feature) => feature.properties.draft)
        .map((feature) => [String(feature.id), feature]),
    );
    const wanted = new Set(this.#draft.map((thing) => thing.id));
    const extra = [...drawn.keys()].filter((id) => !wanted.has(id));
    const selected = extra.find((id) => drawn.get(id)?.properties.selected);
    if (selected) draw.deselectFeature(selected);
    if (extra.length) draw.removeFeatures(extra);
    const missing: GeoJSONStoreFeatures[] = [];
    for (const { id, kind, place } of this.#draft) {
      const feature = drawn.get(id);
      if (!feature)
        missing.push({
          id,
          type: "Feature",
          geometry: geometryOf(place),
          properties: { mode: MODES[kind], kind, draft: true },
        });
      else if (JSON.stringify(placeOf(feature)) !== JSON.stringify(place))
        draw.updateFeatureGeometry(id, geometryOf(place));
    }
    if (missing.length) draw.addFeatures(missing);
  }

  /** Draws what is saved, without what is being changed. */
  #paint() {
    const map = this.#map;
    if (!map || !this.#draw) return;
    const changing = new Set(this.#draft.map((thing) => thing.id));
    const still = this.#saved.filter((thing) => !changing.has(thing.id));
    const put = (source: string, things: Thing[]) =>
      map.getSource<GeoJSONSource>(source)?.setData({
        type: "FeatureCollection",
        features: things.map(({ id, kind, dashed, place }) => ({
          type: "Feature",
          properties: { id, kind, dashed },
          geometry: geometryOf(place),
        })),
      });
    put(
      "areas",
      still.filter((thing) => isArea(thing.place)),
    );
    put(
      "spots",
      still.filter((thing) => !isArea(thing.place)),
    );
    map.getSource<GeoJSONSource>("names")?.setData({
      type: "FeatureCollection",
      features: [...still, ...this.#draft].map((thing) => ({
        type: "Feature",
        properties: { code: thing.code, is_area: isArea(thing.place) },
        geometry: { type: "Point", coordinates: thing.label },
      })),
    });
  }

  /** The library draws solid outlines; blocks keep the dashes they have when saved. */
  #dash(map: MapLibre) {
    if (map.getLayer("td-polygon-outline"))
      map.setPaintProperty("td-polygon-outline", "line-dasharray", [
        "case",
        ["==", ["get", "mode"], "block"],
        ["literal", [2, 2]],
        ["literal", [1, 0]],
      ]);
  }

  #listen(map: MapLibre, draw: TerraDraw) {
    draw.on("finish", (id, { mode }) => {
      const feature = draw.getSnapshotFeature(id);
      const place = feature && placeOf(feature);
      if (mode === "ruler" || !place) return;
      if (feature.properties.draft) {
        this.#say({ changed: { id, place } });
        return;
      }
      const kind = isArea(place)
        ? mode === "block"
          ? "block"
          : "quadrant"
        : this.#tool;
      draw.updateFeatureProperties(id, { kind, draft: true });
      this.#say({ drawn: { id, kind, place } });
    });
    draw.on("select", (id) => {
      if (this.#quiet) return;
      this.#selected = String(id);
      this.#say({ selected: this.#selected });
    });
    draw.on("deselect", () => {
      if (this.#quiet) return;
      this.#selected = "";
      this.#say({ selected: null });
    });
    draw.on("change", () => {
      cancelAnimationFrame(this.#frame);
      this.#frame = requestAnimationFrame(() => {
        this.#count();
        this.#measure();
      });
    });
    map.on("click", (event) => {
      const touched = this.#tool === "select" && this.#touched(event.point);
      if (touched) this.#say({ touched });
    });
    map.on("mousemove", (event) => {
      const id =
        this.#tool === "select" ? this.#touched(event.point) : undefined;
      if (id === this.#over?.id) return;
      if (this.#over) map.setFeatureState(this.#over, { over: false });
      this.#over = undefined;
      const thing = this.#saved.find((thing) => thing.id === id);
      if (id && thing) {
        this.#over = { source: isArea(thing.place) ? "areas" : "spots", id };
        map.setFeatureState(this.#over, { over: true });
      }
    });
  }

  /** The saved thing under the pointer. Points win over blocks, and blocks over quadrants. */
  #touched({ x, y }: { x: number; y: number }): string | undefined {
    const [map, draw] = [this.#map, this.#draw];
    if (!map || !draw) return;
    const near = (feature: GeoJSONStoreFeatures) => {
      if (feature.geometry.type !== "Point") return false;
      const [lon = 0, lat = 0] = feature.geometry.coordinates;
      const at = map.project([lon, lat]);
      return Math.hypot(at.x - x, at.y - y) < 12;
    };
    // A corner or a point being changed.
    if (draw.getSnapshot().some(near)) return;
    const found = (layers: string[], reach: number) =>
      map.queryRenderedFeatures(
        [
          [x - reach, y - reach],
          [x + reach, y + reach],
        ],
        { layers },
      )[0]?.properties.id as string | undefined;
    const small = found(["sampling", "release"], 6) ?? found(["block"], 1);
    if (small) return small;
    const { lng, lat } = map.unproject([x, y]);
    const own = draw
      .getFeaturesAtLngLat({ lng, lat })
      .some((feature) => feature.properties.draft);
    return own ? undefined : found(["quadrant"], 1);
  }

  /** How many corners the area being drawn has. */
  #count() {
    const count = Number(
      this.#drawing()?.properties.committedCoordinateCount ?? 0,
    );
    if (count === this.#corners) return;
    this.#corners = count;
    this.#say({ corners: count });
  }

  /** The area being drawn. */
  #drawing() {
    if (this.#tool !== "quadrant" && this.#tool !== "block") return;
    return this.#draw
      ?.getSnapshot()
      .find(
        ({ properties, geometry }) =>
          properties.mode === MODES[this.#tool] &&
          !properties.draft &&
          geometry.type === "Polygon",
      );
  }

  /** The length of each side on the map, and the total in a corner. */
  #measure() {
    for (const label of this.#labels) label.remove();
    this.#labels = [];
    this.#card.hidden = true;
    if (!this.#draw) return;
    if (this.#tool === "measure") {
      const paths = this.#ruler().map(({ geometry }) =>
        geometry.type === "LineString" ? sides(geometry.coordinates) : [],
      );
      for (const side of paths.flat().slice(0, MAX_LABELS))
        this.#label(side, "ruler");
      const total = paths.flat().reduce((sum, side) => sum + side.meters, 0);
      if (total > 0)
        this.#show(
          say("Regla", "Ruler"),
          [[say("Distancia total", "Total distance"), length(total)]],
          say(
            "Solo mide; no se guarda. Esc borra.",
            "Only measures; nothing is saved. Esc clears.",
          ),
        );
      return;
    }
    const drawing = this.#drawing();
    const shown =
      drawing ??
      this.#draw.getSnapshot().find((feature) => feature.id === this.#selected);
    const ring =
      shown?.geometry.type === "Polygon"
        ? shown.geometry.coordinates[0]
        : undefined;
    if (!ring || ring.length < 3) return;
    const lengths = sides(ring);
    // While drawing, the last side closes the area and the one before follows the pointer.
    const live = drawing ? lengths.length - 2 : -1;
    lengths
      .slice(0, MAX_LABELS)
      .forEach((side, i) => void this.#label(side, i === live ? "live" : ""));
    if (ring.length < 4) return;
    const kind = drawing ? this.#tool : shown?.properties.kind;
    this.#show(
      kind === "block" ? say("Manzana", "Block") : say("Cuadrante", "Quadrant"),
      [
        [
          say("Perímetro", "Perimeter"),
          length(lengths.reduce((sum, side) => sum + side.meters, 0)),
        ],
        [say("Área", "Area"), surface(area(ring))],
      ],
    );
  }

  #label(
    { meters, middle }: { meters: number; middle: [number, number] },
    look: string,
  ) {
    const [map, library] = [this.#map, this.#library];
    if (!map || !library) return;
    const element = document.createElement("span");
    element.className = `side ${look}`;
    element.textContent = length(meters);
    this.#labels.push(
      new library.Marker({ element }).setLngLat(middle).addTo(map),
    );
  }

  #show(title: string, rows: [string, string][], note = "") {
    const line = (tag: string, text: string) => {
      const element = document.createElement(tag);
      element.textContent = text;
      return element;
    };
    const list = document.createElement("dl");
    list.append(
      ...rows.flatMap(([name, value]) => [line("dt", name), line("dd", value)]),
    );
    this.#card.replaceChildren(
      line("strong", title),
      list,
      ...(note ? [line("p", note)] : []),
    );
    this.#card.hidden = false;
  }
}

customElements.define("territory-map", TerritoryMap);
