// The weather between the corners of the grid, without corners or seams.

export type Grid = {
  /** Twentieths of a degree between corners. */
  step: number;
  /** Row and column of each corner, in twentieths of a degree. */
  corners: [number, number][];
};

/** One day, or the whole week, with a value for each corner. */
export type Frame = {
  values: number[];
  /** Speed, and degrees from the north of where the wind comes from. */
  wind: number[];
  from: number[];
};

export type Stop = [value: number, color: string];

/** Twentieths of a degree in a degree, as in the server. */
const DEGREE = 20;
/** Pixels between corners. The graphics card softens the rest. */
export const PIXELS = 10;

export class Lattice {
  readonly rows: number;
  readonly columns: number;
  /** West, south, east and north, in degrees. */
  readonly bounds: [number, number, number, number];
  /** Where each corner goes, by rows from the south. */
  readonly #place: (number | undefined)[];
  readonly #step: number;
  readonly #south: number;
  readonly #west: number;
  /** 1 where the weather is known. */
  readonly known: Float32Array;

  constructor({ step, corners }: Grid) {
    const on = (value: number) => value % step === 0;
    const kept = corners.filter(([row, column]) => on(row) && on(column));
    const rows = kept.map((c) => c[0] / step);
    const columns = kept.map((c) => c[1] / step);
    this.#step = step;
    this.#south = Math.min(...rows);
    this.#west = Math.min(...columns);
    this.rows = kept.length ? Math.max(...rows) - this.#south + 1 : 0;
    this.columns = kept.length ? Math.max(...columns) - this.#west + 1 : 0;
    const size = this.rows * this.columns;
    this.known = new Float32Array(size);
    this.#place = corners.map(([row, column]) => {
      if (!on(row) || !on(column)) return;
      const place =
        (row / step - this.#south) * this.columns + column / step - this.#west;
      this.known[place] = 1;
      return place;
    });
    const degree = step / DEGREE;
    this.bounds = [
      this.#west * degree,
      this.#south * degree,
      (this.#west + this.columns - 1) * degree,
      (this.#south + this.rows - 1) * degree,
    ];
  }

  /** From degrees to corners, counted from the southwest. */
  find(lat: number, lon: number): [y: number, x: number] {
    const scale = DEGREE / this.#step;
    return [lat * scale - this.#south, lon * scale - this.#west];
  }

  /** The values in their places. Unknown corners copy their neighbors, only so the known ones keep their color. */
  spread(values: number[]): Float32Array {
    const found = new Float32Array(this.known.length);
    const known = Float32Array.from(this.known);
    this.#place.forEach((place, i) => {
      if (place !== undefined) found[place] = values[i] ?? 0;
    });
    for (let missing = true, turns = 0; missing && turns < known.length;) {
      missing = false;
      turns++;
      const before = Float32Array.from(known);
      for (let place = 0; place < known.length; place++) {
        if (known[place]) continue;
        missing = true;
        const x = place % this.columns;
        let [sum, count] = [0, 0];
        for (const [next, isInside] of [
          [place - 1, x > 0],
          [place + 1, x < this.columns - 1],
          [place - this.columns, place >= this.columns],
          [place + this.columns, place + this.columns < known.length],
        ] as const) {
          if (!isInside || !before[next]) continue;
          sum += found[next] ?? 0;
          count++;
        }
        if (!count) continue;
        found[place] = sum / count;
        known[place] = 1;
      }
    }
    return found;
  }

  /** How much is known in a place: 1 is all, and 0 is nothing or outside. */
  sure(y: number, x: number): number {
    if (y < 0 || x < 0 || y > this.rows - 1 || x > this.columns - 1) return 0;
    return this.#mix(this.known, y, x, linear);
  }

  /** The value in a place, along a curve that passes through every corner. */
  at(values: Float32Array, y: number, x: number): number {
    return this.#mix(values, y, x, curve);
  }

  #mix(
    values: Float32Array,
    y: number,
    x: number,
    weigh: (t: number) => number[],
  ) {
    const [south, west] = [Math.floor(y), Math.floor(x)];
    const [up, right] = [weigh(y - south), weigh(x - west)];
    let sum = 0;
    for (let i = 0; i < 4; i++) {
      const row = Math.min(Math.max(south + i - 1, 0), this.rows - 1);
      for (let j = 0; j < 4; j++) {
        const weight = (up[i] ?? 0) * (right[j] ?? 0);
        if (!weight) continue;
        const column = Math.min(Math.max(west + j - 1, 0), this.columns - 1);
        sum += (values[row * this.columns + column] ?? 0) * weight;
      }
    }
    return sum;
  }
}

const linear = (t: number) => [0, 1 - t, t, 0];
/** Catmull-Rom. */
const curve = (t: number) => [
  (-t + 2 * t ** 2 - t ** 3) / 2,
  (2 - 5 * t ** 2 + 3 * t ** 3) / 2,
  (t + 4 * t ** 2 - 3 * t ** 3) / 2,
  (t ** 3 - t ** 2) / 2,
];

/** The weather of a moment. Wind is how far it goes to the east and to the north, so it can be mixed. */
export type Moment = {
  values: Float32Array;
  east: Float32Array;
  north: Float32Array;
};

export function moment(lattice: Lattice, frame: Frame): Moment {
  const part = (turn: (angle: number) => number) =>
    lattice.spread(
      frame.wind.map(
        // It comes from there, so it goes to the other side.
        (speed, i) => -speed * turn(((frame.from[i] ?? 0) * Math.PI) / 180),
      ),
    );
  return {
    values: lattice.spread(frame.values),
    east: part(Math.sin),
    north: part(Math.cos),
  };
}

/** Between two moments: 0 is the first and 1 is the second. */
export function between(a: Moment, b: Moment, share: number): Moment {
  const mix = (from: Float32Array, to: Float32Array) =>
    from.map((value, i) => value + ((to[i] ?? value) - value) * share);
  return {
    values: mix(a.values, b.values),
    east: mix(a.east, b.east),
    north: mix(a.north, b.north),
  };
}

/** `#1a5dff` or `#1a5dff80` */
const channels = (color: string) =>
  [1, 3, 5, 7].map((start) =>
    Number.parseInt(color.slice(start, start + 2) || "ff", 16),
  );

/** Colors of a scale that is always the same, so a color means the same in any week. */
export function ramp(stops: Stop[]) {
  const read = stops.map(([value, color]) => [value, channels(color)] as const);
  return (value: number): number[] => {
    const next = read.findIndex(([limit]) => value < limit);
    const [high, last] = read.at(next) ?? [0, [0, 0, 0, 0]];
    const [low, first] = read[next - 1] ?? [high, last];
    if (high === low || next < 0) return last;
    const share = (value - low) / (high - low);
    return first.map((from, i) => from + ((last[i] ?? 0) - from) * share);
  };
}

export function paint(
  canvas: HTMLCanvasElement,
  lattice: Lattice,
  values: Float32Array,
  color: (value: number) => number[],
) {
  const pen = canvas.getContext("2d");
  if (!pen) return;
  const { width, height } = canvas;
  const picture = pen.createImageData(width, height);
  for (let py = 0; py < height; py++) {
    const y = lattice.rows - 1 - (py + 0.5) / PIXELS;
    for (let px = 0; px < width; px++) {
      const x = (px + 0.5) / PIXELS;
      const [red = 0, green = 0, blue = 0, alpha = 0] = color(
        lattice.at(values, y, x),
      );
      picture.data.set(
        [red, green, blue, alpha * lattice.sure(y, x)],
        (py * width + px) * 4,
      );
    }
  }
  pen.putImageData(picture, 0, 0);
}
