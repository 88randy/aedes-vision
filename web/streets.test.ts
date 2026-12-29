import { afterEach, expect, spyOn, test } from "bun:test";
import { streets } from "../e2e/streets";
import { covers, orNotFound, WholeSource } from "./streets";

const fetched = spyOn(globalThis, "fetch");
afterEach(() => fetched.mockReset());

/** Answers with this many bytes each time, one after the other. */
function answers(...sizes: number[]) {
  for (const size of sizes)
    fetched.mockImplementationOnce(
      (async () =>
        new Response(new Uint8Array(size), {
          status: 206,
        })) as unknown as typeof fetch,
    );
}
const source = new WholeSource("https://example.test/map.pmtiles");

test("a part that arrives short is asked for again", async () => {
  answers(0, 40, 100);
  expect((await source.getBytes(500, 100)).data.byteLength).toBe(100);
  expect(fetched).toHaveBeenCalledTimes(3);
});

test("a part that never arrives whole is an error", async () => {
  answers(0, 0, 0);
  expect(source.getBytes(500, 100)).rejects.toThrow("missing");
});

test("a file smaller than its first part is fine", async () => {
  answers(60);
  expect((await source.getBytes(0, 100)).data.byteLength).toBe(60);
  expect(fetched).toHaveBeenCalledTimes(1);
});

test("a place without streets is not found, so the map shows it from farther away", async () => {
  const asked = [{ url: "" }, new AbortController()] as const;
  const load = (size: number) =>
    orNotFound(async () => ({ data: new Uint8Array(size) }))(...asked);
  expect(load(0)).rejects.toMatchObject({ status: 404 });
  expect((await load(3)).data).toHaveLength(3);
});

test("a phone notices that its streets do not reach all its points", async () => {
  const file = streets(4.65, -74.08);
  const map = async (offset: number, length: number) =>
    file.slice(offset, offset + length).buffer;
  Object.assign(globalThis, { window: { aedes: { map } } });
  expect(await covers([[-74.08, 4.65]])).toBe(true);
  expect(
    await covers([
      [-74.08, 4.65],
      [-99.17, 19.41],
    ]),
  ).toBe(false);
  Reflect.deleteProperty(globalThis, "window");
});
