import { expect, test } from "bun:test";
import { area, distance, length, sides, surface } from "./measure";

test("sizes match the ones of the server", () => {
  const ring = [
    [0, 0],
    [0.01, 0],
    [0.01, 0.01],
    [0, 0.01],
    [0, 0],
  ];
  expect(distance([0, 0], [0, 1])).toBeCloseTo(111_195.08, 1);
  expect(Math.abs(area(ring) - 1_236_431)).toBeLessThan(100);
  expect(sides(ring)).toHaveLength(4);
  expect(sides([ring[0], ring[0]] as number[][])).toEqual([]);
});

test("sizes are written for people", () => {
  expect([4.26, 48.4, 1386].map((m) => length(m))).toEqual([
    "4.3 m",
    "48 m",
    "1.39 km",
  ]);
  expect([850, 122_438].map((m2) => surface(m2))).toEqual([
    "850 m²",
    "12.24 ha (122,438 m²)",
  ]);
  expect([48, 1609.344].map((m) => length(m, true))).toEqual([
    "157 ft",
    "1 mi",
  ]);
  expect([850, 122_438].map((m2) => surface(m2, true))).toEqual([
    "9,149 ft²",
    "30.26 acres",
  ]);
});
