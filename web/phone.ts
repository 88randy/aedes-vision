// What the field app asks of the phone. Outside the phone, a browser and a local
// process take its place, so the whole app can be tried and tested on a computer.

import { say } from "./words";

type Invoke = <T>(command: string, args?: object) => Promise<T>;
type Position = {
  latitude: number;
  longitude: number;
  accuracy_m: number | null;
};

declare global {
  interface Window {
    __TAURI__?: { core: { invoke: Invoke } };
    /** Only in the field app. */
    aedes: typeof phone;
  }
}

const invoke = window.__TAURI__?.core.invoke;

const scanner = "plugin:barcode-scanner|";

/** The camera shows behind the page, which only keeps a way out. */
async function scan(invoke: Invoke): Promise<string | null> {
  const { camera } = await invoke<{ camera: string }>(
    `${scanner}request_permissions`,
  );
  if (camera !== "granted") throw "no_camera";
  const page = document.documentElement;
  const cancel = document.createElement("button");
  cancel.className = "cancel-scan";
  cancel.textContent = say("Cancelar", "Cancel");
  cancel.onclick = () => history.back();
  // The back button of the phone only leaves the camera, not the screen under it.
  const back = Promise.withResolvers<void>();
  const leave = (event: PopStateEvent) => {
    event.stopImmediatePropagation();
    back.resolve();
  };
  history.pushState("scan", "");
  addEventListener("popstate", leave, { capture: true, once: true });
  page.classList.add("scanning");
  document.body.append(cancel);
  let left = false;
  back.promise.then(() => {
    left = true;
    return invoke(`${scanner}cancel`);
  });
  try {
    const options = { formats: ["QR_CODE"], windowed: true };
    const found = await invoke<{ content: string }>(`${scanner}scan`, options);
    return left ? null : found.content;
  } catch {
    if (left) return null;
    throw "no_camera";
  } finally {
    if (!left) {
      history.back();
      await back.promise;
    }
    cancel.remove();
    page.classList.remove("scanning");
  }
}

const phone = {
  /** Asks the application. Fails with the code of the problem. */
  async call(name: string, args: string): Promise<string> {
    if (invoke) return invoke("call", { name, args });
    const response = await fetch(`/call/${name}`, {
      method: "POST",
      body: args,
    });
    const text = await response.text();
    if (!response.ok) throw text;
    return text;
  },

  /** The text of a QR code, or nothing when the person goes back. */
  async scan(): Promise<string | null> {
    return invoke ? scan(invoke) : prompt(say("Código", "Code"));
  },

  /** Where the phone is, or nothing when it cannot be known soon. */
  async locate(): Promise<string | null> {
    if (invoke) return invoke("locate");
    return new Promise((resolve) => {
      navigator.geolocation.getCurrentPosition(
        ({ coords }) => {
          const { latitude, longitude, accuracy: accuracy_m } = coords;
          resolve(
            JSON.stringify({
              latitude,
              longitude,
              accuracy_m,
            } satisfies Position),
          );
        },
        () => resolve(null),
        { enableHighAccuracy: true, timeout: 15_000, maximumAge: 10_000 },
      );
    });
  },

  /** Part of the street map saved in the phone. Fails when there is none. */
  async map(offset: number, length: number): Promise<ArrayBuffer> {
    if (invoke) return invoke("map_bytes", { offset, length });
    const response = await fetch(`/map/${offset}/${length}`);
    if (response.status !== 200) throw "no_map";
    return response.arrayBuffer();
  },

  /** Installs the version that is already downloaded. When it works, the app closes. */
  async install(): Promise<void> {
    if (invoke) return invoke("install");
    const response = await fetch("/install", { method: "POST" });
    if (!response.ok) throw await response.text();
  },

  /** Opens the maps app of the phone. */
  async directions(latitude: number, longitude: number): Promise<void> {
    if (invoke) await invoke("directions", { latitude, longitude });
    else
      open(
        `https://www.openstreetmap.org/?mlat=${latitude}&mlon=${longitude}`,
        "_blank",
        "noopener",
      );
  },
};

window.aedes = phone;

export {};
