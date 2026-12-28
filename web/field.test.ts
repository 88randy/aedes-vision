import { expect, test } from "bun:test";
import { at } from "./field";

const corner = (lat: number, lon: number, value: number, from: number) => ({
  lat,
  lon,
  value,
  wind: 10,
  from,
});

test("the weather changes evenly between corners, and is unknown outside", () => {
  const corners = [
    corner(19, -99, 20, 350),
    corner(19, -98.95, 20, 10),
    corner(19.05, -99, 24, 350),
    corner(19.05, -98.95, 24, 10),
  ];
  const [middle, ...outside] = at(corners, [
    [19.025, -98.975],
    [19.025, -97],
  ]);
  expect(middle?.value).toBeCloseTo(22);
  // From the north on average, so it goes to the south.
  expect(middle?.to).toBeCloseTo(180);
  expect(outside).toEqual([]);
});
