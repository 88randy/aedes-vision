// The camera of whoever scans a code. A computer can have several, and some of them never start:
// the one that recognizes faces, a virtual one, or one that another program is using.

const KEPT = "aedes-camera";

/** Opens the chosen camera, or the first one that starts. Fails with the name of the problem. */
export async function openCamera(chosen) {
  const media = navigator.mediaDevices;
  const start = (video) => media.getUserMedia({ video, audio: false });
  const exactly = (id) => start({ deviceId: { exact: id } });
  const last = chosen || localStorage.getItem(KEPT);
  let problem;
  const attempt = async (open) => {
    try {
      return await open();
    } catch (error) {
      problem ??= error.name;
    }
  };
  let stream = last ? await attempt(() => exactly(last)) : undefined;
  if (!chosen) {
    stream ??= await attempt(() => start({ facingMode: "environment" }));
    if (!stream && problem !== "NotAllowedError")
      for (const { deviceId } of await cameras())
        stream ??= await attempt(() => exactly(deviceId));
  }
  if (!stream) throw (await isSystem(problem)) ? "SystemDenied" : problem;
  const used = stream.getVideoTracks()[0]?.getSettings().deviceId;
  if (used) localStorage.setItem(KEPT, used);
  return stream;
}

/** The page has permission, so who says no is the computer. */
async function isSystem(problem) {
  if (problem !== "NotAllowedError") return false;
  const given = await navigator.permissions
    ?.query({ name: "camera" })
    .catch(() => undefined);
  return given?.state === "granted";
}

async function cameras() {
  const devices = await navigator.mediaDevices.enumerateDevices();
  return devices.filter((d) => d.kind === "videoinput" && d.deviceId);
}

/** The camera after the one in use, or nothing when there is only one. */
export async function nextCamera() {
  const all = (await cameras()).map((camera) => camera.deviceId);
  const at = all.indexOf(localStorage.getItem(KEPT));
  return all.length > 1 ? all[(at + 1) % all.length] : undefined;
}
