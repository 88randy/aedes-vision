// Copies the map to the interface. Trunk runs it before each build.
import { cp, rm } from "node:fs/promises";

const root = `${import.meta.dir}/..`;
const out = `${root}/crates/ui/assets/map`;
const library = `${root}/node_modules/maplibre-gl`;
await rm(out, { recursive: true, force: true });
const result = await Bun.build({
  entrypoints: [`${root}/web/map.ts`],
  outdir: out,
  minify: true,
  splitting: true,
  target: "browser",
});
if (!result.success) throw new AggregateError(result.logs);
await Promise.all([
  cp(`${library}/dist/maplibre-gl.css`, `${out}/maplibre-gl.css`),
  cp(`${library}/dist/maplibre-gl-worker.mjs`, `${out}/maplibre-gl-worker.mjs`),
  cp(`${library}/LICENSE.txt`, `${out}/LICENSE.txt`),
]);
