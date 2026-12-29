// A map that says where it was left, to open there next time.
import type { Map as MapLibre } from "maplibre-gl";
import { open } from "./base";

class HomeMap extends HTMLElement {
  #map?: MapLibre;

  async connectedCallback() {
    const opened = await open(this, {}, () => []);
    if (!opened) return;
    const { map, library } = opened;
    this.#map = map;
    const locate = new library.GeolocateControl({
      fitBoundsOptions: { maxZoom: 12 },
      showUserLocation: false,
    });
    map.addControl(locate, "top-right");
    map.on("load", () => {
      this.dataset.ready = "";
    });
    map.on("moveend", () => {
      const { lng, lat } = map.getCenter().wrap();
      const places = [lng, lat].map((degrees) => degrees.toFixed(5));
      const detail = `${places},${map.getZoom().toFixed(2)}`;
      this.dispatchEvent(new CustomEvent("pick", { detail }));
    });
  }

  disconnectedCallback() {
    this.#map?.remove();
    this.#map = undefined;
  }
}

customElements.define("home-map", HomeMap);
