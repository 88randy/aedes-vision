// What the field app asks of the phone. Outside the phone, a browser and a local
// process take its place, so the whole app can be tried and tested on a computer.

type Invoke = <T>(command: string, args?: object) => Promise<T>;
type Position = {
  latitude: number;
  longitude: number;
  accuracy_m: number | null;
};

declare global {
  interface Window {
    __TAURI__?: { core: { invoke: Invoke } };
    aedes: typeof phone;
  }
}

const invoke = window.__TAURI__?.core.invoke;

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
    return invoke ? invoke("scan") : prompt("Código");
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
