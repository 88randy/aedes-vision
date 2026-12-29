// Thin lines that go where the wind goes, drawn over the map.
import type { Map as MapLibre } from "maplibre-gl";
import type { Lattice, Moment } from "./field";

/** Pixels between the places where the wind is read. */
const CELL = 32;
/** Pixels of map for each line. */
const ROOM = 1500;
/** Turns of the drawing that a line lives. */
const LIFE = 110;
/** Lines drawn at once for whoever asked for less motion. */
const STILL = 34;

type Line = { x: number; y: number; age: number };

export class Wind {
  readonly #canvas = document.createElement("canvas");
  readonly #map: MapLibre;
  readonly #isStill = matchMedia("(prefers-reduced-motion: reduce)");
  #lattice?: Lattice;
  #moment?: Moment;
  #lines: Line[] = [];
  /** To the right and down, in pixels for each turn, by rows. */
  #flow = new Float32Array();
  #columns = 0;
  #turn = 0;
  #isSeen = true;
  readonly #watch: IntersectionObserver;

  constructor(map: MapLibre) {
    this.#map = map;
    this.#canvas.className = "wind";
    this.#canvas.ariaHidden = "true";
    map.getCanvasContainer().append(this.#canvas);
    map.on("move", () => this.#reset());
    map.on("resize", () => this.#reset());
    // Nothing is drawn while the map is out of the screen.
    this.#watch = new IntersectionObserver(([entry]) => {
      this.#isSeen = entry?.isIntersecting ?? true;
      this.#start();
    });
    this.#watch.observe(this.#canvas);
  }

  /** Without a moment, the lines go away. */
  show(lattice: Lattice, moment: Moment | undefined) {
    const wasShown = this.#moment !== undefined;
    this.#lattice = lattice;
    this.#moment = moment;
    if (moment && wasShown && !this.#isStill.matches) this.#read();
    else this.#reset();
  }

  stop() {
    cancelAnimationFrame(this.#turn);
    this.#watch.disconnect();
    this.#canvas.remove();
  }

  #reset() {
    const { clientWidth: width, clientHeight: height } =
      this.#map.getContainer();
    const scale = Math.min(devicePixelRatio, 2);
    // Changing the size also clears what was drawn.
    this.#canvas.width = width * scale;
    this.#canvas.height = height * scale;
    this.#canvas.getContext("2d")?.scale(scale, scale);
    this.#read();
    this.#lines = this.#moment
      ? Array.from({ length: Math.round((width * height) / ROOM) }, () => ({
          x: Math.random() * width,
          y: Math.random() * height,
          age: Math.random() * LIFE,
        }))
      : [];
    this.#start();
  }

  /** The wind in each cell of the screen, so each line only looks at the nearest ones. */
  #read() {
    const [lattice, moment] = [this.#lattice, this.#moment];
    if (!lattice || !moment) return;
    const { clientWidth, clientHeight } = this.#map.getContainer();
    this.#columns = Math.ceil(clientWidth / CELL) + 2;
    const rows = Math.ceil(clientHeight / CELL) + 2;
    this.#flow = new Float32Array(this.#columns * rows * 2);
    for (let row = 0; row < rows; row++) {
      for (let column = 0; column < this.#columns; column++) {
        const { lat, lng } = this.#map.unproject([column * CELL, row * CELL]);
        const place = lattice.find(lat, lng);
        if (!lattice.sure(...place)) continue;
        const east = lattice.at(moment.east, ...place);
        const north = lattice.at(moment.north, ...place);
        const speed = Math.hypot(east, north);
        if (!speed) continue;
        // Slow winds still move, and strong ones do not jump.
        const pace = (0.25 + 0.16 * Math.sqrt(speed)) / speed;
        const at = (row * this.#columns + column) * 2;
        this.#flow[at] = east * pace;
        this.#flow[at + 1] = -north * pace;
      }
    }
  }

  #start() {
    cancelAnimationFrame(this.#turn);
    if (!this.#moment || !this.#isSeen) return;
    if (this.#isStill.matches) {
      for (let i = 0; i < STILL; i++) this.#draw(false);
      return;
    }
    const turn = () => {
      this.#draw(true);
      this.#turn = requestAnimationFrame(turn);
    };
    this.#turn = requestAnimationFrame(turn);
  }

  #draw(isFading: boolean) {
    const pen = this.#canvas.getContext("2d");
    if (!pen) return;
    const { clientWidth: width, clientHeight: height } =
      this.#map.getContainer();
    if (isFading) {
      pen.globalCompositeOperation = "destination-in";
      pen.fillStyle = "rgb(0 0 0 / 0.94)";
      pen.fillRect(0, 0, width, height);
      pen.globalCompositeOperation = "source-over";
    }
    pen.lineWidth = 1.6;
    pen.lineCap = "round";
    pen.strokeStyle = "rgb(255 255 255 / 0.85)";
    pen.beginPath();
    for (const line of this.#lines) {
      const [dx, dy] = this.#at(line.x, line.y);
      const [x, y] = [line.x + dx, line.y + dy];
      const isGone = x < 0 || y < 0 || x > width || y > height;
      if (isFading && (isGone || line.age++ > LIFE || (!dx && !dy))) {
        line.x = Math.random() * width;
        line.y = Math.random() * height;
        line.age = 0;
        continue;
      }
      pen.moveTo(line.x, line.y);
      pen.lineTo(x, y);
      line.x = x;
      line.y = y;
    }
    pen.stroke();
  }

  #at(x: number, y: number): [number, number] {
    const [column, row] = [Math.floor(x / CELL), Math.floor(y / CELL)];
    const [right, down] = [x / CELL - column, y / CELL - row];
    const read = (part: number) => {
      const near = (dy: number, dx: number) =>
        this.#flow[((row + dy) * this.#columns + column + dx) * 2 + part] ?? 0;
      return (
        (near(0, 0) * (1 - right) + near(0, 1) * right) * (1 - down) +
        (near(1, 0) * (1 - right) + near(1, 1) * right) * down
      );
    };
    return [read(0), read(1)];
  }
}
