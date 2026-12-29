import { expect, test } from "bun:test";
import { between, Lattice, moment, ramp } from "./field";

const square: [number, number][] = [
  [380, -1980],
  [380, -1979],
  [381, -1980],
  [381, -1979],
];
const windy = (from: number[], values = [20, 20, 24, 24]) => ({
  values,
  wind: [10, 10, 10, 10],
  from,
});

test("the weather changes evenly between corners, and is unknown outside", () => {
  const lattice = new Lattice({ step: 1, corners: square });
  expect(lattice.bounds).toEqual([-99, 19, -98.95, 19.05]);
  const now = moment(lattice, windy([350, 10, 350, 10]));
  const [y, x] = lattice.find(19.025, -98.975);
  expect(lattice.at(now.values, y, x)).toBeCloseTo(22);
  expect(lattice.at(now.values, 1, 0)).toBeCloseTo(24);
  // From the north on average, so it goes to the south.
  expect(lattice.at(now.east, y, x)).toBeCloseTo(0);
  expect(lattice.at(now.north, y, x)).toBeLessThan(-9);
  expect(lattice.sure(y, x)).toBeCloseTo(1);
  expect(lattice.sure(...lattice.find(19.025, -97))).toBe(0);
});

test("a corner without weather is not painted, and does not change its neighbors", () => {
  const lattice = new Lattice({
    step: 2,
    corners: [
      [0, 0],
      [0, 2],
      [0, 4],
      [2, 0],
      [2, 4],
      // Between corners of the map, so only the numbers of the center use it.
      [1, 1],
    ],
  });
  expect([lattice.rows, lattice.columns]).toEqual([2, 3]);
  const values = lattice.spread([5, 5, 5, 5, 5, 90]);
  expect([...values]).toEqual([5, 5, 5, 5, 5, 5]);
  expect(lattice.sure(1, 1)).toBe(0);
  expect(lattice.sure(0.5, 1)).toBeCloseTo(0.5);
});

test("a day turns into the next one", () => {
  const lattice = new Lattice({ step: 1, corners: square });
  const [north, south] = [
    moment(lattice, windy([0, 0, 0, 0])),
    moment(lattice, windy([180, 180, 180, 180], [30, 30, 30, 30])),
  ];
  const half = between(north, south, 0.5);
  expect(half.values[0]).toBeCloseTo(25);
  expect(half.north[0]).toBeCloseTo(0);
});

test("a color means the same value every time", () => {
  const color = ramp([
    [0, "#00000000"],
    [10, "#0000ff"],
    [20, "#ff0000"],
  ]);
  expect(color(-5)).toEqual([0, 0, 0, 0]);
  expect(color(5)).toEqual([0, 0, 127.5, 127.5]);
  expect(color(10)).toEqual([0, 0, 255, 255]);
  expect(color(15)).toEqual([127.5, 0, 127.5, 255]);
  expect(color(99)).toEqual([255, 0, 0, 255]);
});
