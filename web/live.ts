// The live map: people that move, the way they came, and the stops.
import type {
  ExpressionSpecification,
  FilterSpecification,
  GeoJSONSource,
  Map as MapLibre,
  Marker,
} from "maplibre-gl";
import { boundsOf, EMPTY, type Library, open } from "./base";
import { say } from "./words";

type Place = [lat: number, lon: number];
type Person = {
  id: string;
  initials: string;
  name: string;
  look: "fresh" | "stale" | "ended";
  place: Place;
};
type Stop = {
  id: string;
  order: number | null;
  name: string;
  is_problem: boolean;
  place: Place;
};
type Scene = {
  people: Person[];
  stops: Stop[];
  known: Place[][];
  gaps: Place[][];
  next: Place[] | null;
  frame: string;
  is_replay: boolean;
  follow: string | null;
  area: Place[];
};

const lonLat = ([lat, lon]: Place): [number, number] => [lon, lat];
const line = (kind: string, places: Place[]) => ({
  type: "Feature" as const,
  properties: { kind },
  geometry: { type: "LineString" as const, coordinates: places.map(lonLat) },
});

class LiveMap extends HTMLElement {
  #map?: MapLibre;
  #library?: Library;
  #scene?: Scene;
  #framed = "";
  #markers = new Map<string, { marker: Marker; stop: () => void }>();

  /** JSON, because the interface is written in Rust. */
  set scene(json: string) {
    if (!json) return;
    this.#scene = JSON.parse(json);
    this.#draw();
  }

  async connectedCallback() {
    const opened = await open(this, { ways: EMPTY, stops: EMPTY }, (color) => {
      const [ink, surface, page, way, problem] = [
        "--ink",
        "--surface",
        "--hover",
        "--map-first",
        "--danger",
      ].map(color) as [string, string, string, string, string];
      const round = { "line-cap": "round", "line-join": "round" } as const;
      const visited: ExpressionSpecification = ["!=", ["get", "order"], ""];
      return [
        {
          id: "next",
          type: "line",
          source: "ways",
          filter: ["in", ["get", "kind"], ["literal", ["next", "gap"]]],
          layout: round,
          paint: {
            "line-color": ink,
            "line-width": 3,
            "line-opacity": 0.6,
            "line-dasharray": [0.1, 2],
          },
        },
        {
          id: "edge",
          type: "line",
          source: "ways",
          filter: ["==", ["get", "kind"], "known"],
          layout: round,
          paint: { "line-color": surface, "line-width": 9 },
        },
        {
          id: "way",
          type: "line",
          source: "ways",
          filter: ["==", ["get", "kind"], "known"],
          layout: round,
          paint: { "line-color": way, "line-width": 5 },
        },
        {
          id: "stops",
          type: "circle",
          source: "stops",
          paint: {
            "circle-radius": ["case", visited, 11, 7],
            "circle-color": [
              "case",
              ["get", "is_problem"],
              problem,
              visited,
              ink,
              surface,
            ],
            "circle-stroke-color": ["case", visited, surface, ink],
            "circle-stroke-width": 2,
          },
        },
        {
          id: "orders",
          type: "symbol",
          source: "stops",
          filter: visited as FilterSpecification,
          layout: {
            "text-field": ["get", "order"],
            "text-size": 12,
            "text-allow-overlap": true,
          },
          paint: { "text-color": surface },
        },
        {
          id: "names",
          type: "symbol",
          source: "stops",
          minzoom: 15,
          layout: {
            "text-field": ["get", "name"],
            "text-size": 12,
            "text-offset": [0, 1.4],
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
    const { map, library } = opened;
    // Leaving before it finishes loading has to take it away too.
    this.#map = map;
    map.on("resize", () => {
      this.#framed = "";
      this.#draw();
    });
    map.on("load", () => {
      this.#library = library;
      this.#draw();
      this.dataset.ready = "";
    });
  }

  disconnectedCallback() {
    for (const { stop } of this.#markers.values()) stop();
    this.#markers.clear();
    this.#map?.remove();
    this.#map = undefined;
  }

  #draw() {
    const [map, scene] = [this.#map, this.#scene];
    if (!map || !scene || !this.#library) return;
    map.getSource<GeoJSONSource>("ways")?.setData({
      type: "FeatureCollection",
      features: [
        ...scene.known.map((places) => line("known", places)),
        ...scene.gaps.map((places) => line("gap", places)),
        ...(scene.next ? [line("next", scene.next)] : []),
      ],
    });
    map.getSource<GeoJSONSource>("stops")?.setData({
      type: "FeatureCollection",
      features: scene.stops.map(({ place, order, ...rest }) => ({
        type: "Feature",
        properties: { ...rest, order: order === null ? "" : `${order}` },
        geometry: { type: "Point", coordinates: lonLat(place) },
      })),
    });
    this.#people(scene);
    this.#look(map, scene);
  }

  #people({ people, is_replay }: Scene) {
    for (const [id, { marker, stop }] of this.#markers) {
      if (people.some((person) => person.id === id)) continue;
      stop();
      marker.remove();
      this.#markers.delete(id);
    }
    for (const person of people) {
      const to = lonLat(person.place);
      let shown = this.#markers.get(person.id);
      if (!shown && this.#map && this.#library) {
        const element = document.createElement("button");
        element.type = "button";
        element.addEventListener("click", () =>
          this.dispatchEvent(new CustomEvent("pick", { detail: person.id })),
        );
        const marker = new this.#library.Marker({ element })
          .setLngLat(to)
          .addTo(this.#map);
        shown = { marker, stop: () => {} };
        this.#markers.set(person.id, shown);
      }
      if (!shown) continue;
      const element = shown.marker.getElement();
      element.className = `${element.className.replace(/\b(rider|fresh|stale|ended)\b/g, "").trim()} rider ${person.look}`;
      element.textContent = person.initials;
      element.title = person.name;
      element.setAttribute(
        "aria-label",
        say(`Ver a ${person.name}`, `See ${person.name}`),
      );
      shown.stop();
      shown.stop = glide(shown.marker, to, is_replay);
    }
  }

  /** Shows everything when asked, and later only follows the person who leaves the picture. */
  #look(map: MapLibre, { people, stops, known, frame, follow, area }: Scene) {
    // The sheet covers the left side on a wide screen.
    const left = this.clientWidth > 900 ? 420 : 48;
    const padding = { top: 64, right: 64, bottom: 48, left };
    if (frame !== this.#framed) {
      const places = [
        ...people.map((p) => p.place),
        ...stops.map((s) => s.place),
        ...known.flat(),
      ];
      const bounds = boundsOf((places.length ? places : area).map(lonLat));
      if (!bounds) return;
      map.fitBounds(bounds, {
        padding,
        maxZoom: 16,
        animate: this.#framed !== "",
        duration: 600,
      });
      this.#framed = frame;
      return;
    }
    const followed = people.find((person) => person.id === follow);
    if (!followed || map.isMoving()) return;
    const at = map.project(lonLat(followed.place));
    const { clientWidth: width, clientHeight: height } = map.getContainer();
    const isInside =
      at.x > left && at.x < width - 32 && at.y > 32 && at.y < height - 32;
    if (!isInside)
      map.easeTo({ center: lonLat(followed.place), padding, duration: 600 });
  }
}

/** Moves a marker little by little, as in the apps people know. */
function glide(
  marker: Marker,
  [lon, lat]: [number, number],
  isInstant: boolean,
): () => void {
  const from = marker.getLngLat();
  const isStill = Math.hypot(lon - from.lng, lat - from.lat) < 1e-7;
  if (
    isInstant ||
    isStill ||
    matchMedia("(prefers-reduced-motion: reduce)").matches
  ) {
    marker.setLngLat([lon, lat]);
    return () => {};
  }
  const lasts = 900;
  const start = performance.now();
  let request = requestAnimationFrame(function step(now) {
    const part = Math.min(Math.max((now - start) / lasts, 0), 1);
    marker.setLngLat([
      from.lng + (lon - from.lng) * part,
      from.lat + (lat - from.lat) * part,
    ]);
    if (part < 1) request = requestAnimationFrame(step);
  });
  return () => cancelAnimationFrame(request);
}

customElements.define("live-map", LiveMap);
