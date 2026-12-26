// A* on a grid (0.5-unit step). Pure, no dependency: tested by astar.test.ts.
export interface Grid { cols: number; rows: number; /** 0 blocked, anything else free. */ data: Uint8Array }
export interface Cell { i: number; j: number }

class Heap {
  private keys: number[] = [];
  private vals: number[] = [];
  get size(): number { return this.vals.length; }
  push(v: number, k: number): void {
    this.vals.push(v); this.keys.push(k);
    let i = this.vals.length - 1;
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (this.keys[p] <= this.keys[i]) break;
      this.swap(i, p); i = p;
    }
  }
  pop(): number {
    const top = this.vals[0];
    const lastV = this.vals.pop() as number, lastK = this.keys.pop() as number;
    if (this.vals.length > 0) {
      this.vals[0] = lastV; this.keys[0] = lastK;
      let i = 0;
      for (;;) {
        const l = 2 * i + 1, r = l + 1;
        let m = i;
        if (l < this.vals.length && this.keys[l] < this.keys[m]) m = l;
        if (r < this.vals.length && this.keys[r] < this.keys[m]) m = r;
        if (m === i) break;
        this.swap(i, m); i = m;
      }
    }
    return top;
  }
  private swap(a: number, b: number): void {
    [this.vals[a], this.vals[b]] = [this.vals[b], this.vals[a]];
    [this.keys[a], this.keys[b]] = [this.keys[b], this.keys[a]];
  }
}

const SQRT2 = Math.SQRT2;

/**
 * Shortest path from `from` to `to`, eight neighbours, without cutting corners. The destination cell is accepted even if blocked
 * (a reserved seat). Returns null if there is no path. The path includes start and end.
 */
export function findPath(grid: Grid, from: Cell, to: Cell): Cell[] | null {
  const { cols, rows, data } = grid;
  if (from.i < 0 || from.j < 0 || from.i >= cols || from.j >= rows || to.i < 0 || to.j < 0 || to.i >= cols || to.j >= rows) return null;
  const start = from.j * cols + from.i, goal = to.j * cols + to.i;
  if (start === goal) return [{ ...from }];
  const g = new Float32Array(cols * rows).fill(Infinity);
  const prev = new Int32Array(cols * rows).fill(-1);
  const closed = new Uint8Array(cols * rows);
  const open = new Heap();
  const hf = (k: number): number => {
    const dx = Math.abs((k % cols) - to.i), dz = Math.abs(Math.floor(k / cols) - to.j);
    return Math.max(dx, dz) + (SQRT2 - 1) * Math.min(dx, dz);
  };
  g[start] = 0;
  open.push(start, hf(start));
  const free = (i: number, j: number): boolean => i >= 0 && j >= 0 && i < cols && j < rows && (data[j * cols + i] !== 0 || j * cols + i === goal);
  while (open.size > 0) {
    const cur = open.pop();
    if (closed[cur] === 1) continue;
    closed[cur] = 1;
    if (cur === goal) break;
    const ci = cur % cols, cj = (cur - ci) / cols;
    for (let dj = -1; dj <= 1; dj++) {
      for (let di = -1; di <= 1; di++) {
        if (di === 0 && dj === 0) continue;
        const ni = ci + di, nj = cj + dj;
        if (!free(ni, nj)) continue;
        if (di !== 0 && dj !== 0 && !(free(ci + di, cj) && free(ci, cj + dj))) continue;
        const nk = nj * cols + ni;
        if (closed[nk] === 1) continue;
        const ng = g[cur] + (di !== 0 && dj !== 0 ? SQRT2 : 1);
        if (ng < g[nk]) { g[nk] = ng; prev[nk] = cur; open.push(nk, ng + hf(nk)); }
      }
    }
  }
  if (prev[goal] === -1) return null;
  const path: Cell[] = [];
  for (let k = goal; k !== -1; k = prev[k]) path.push({ i: k % cols, j: Math.floor(k / cols) });
  return path.reverse();
}

/** Keeps the points where the path changes direction: the walker goes straight between two. */
export function simplify(path: Cell[]): Cell[] {
  if (path.length <= 2) return path;
  const out: Cell[] = [path[0]];
  for (let k = 1; k < path.length - 1; k++) {
    const a = path[k - 1], b = path[k], c = path[k + 1];
    if (b.i - a.i !== c.i - b.i || b.j - a.j !== c.j - b.j) out.push(b);
  }
  out.push(path[path.length - 1]);
  return out;
}

/** Nearest free cell (growing rings). */
export function nearestFree(grid: Grid, c: Cell, maxRing = 8): Cell | null {
  for (let r = 0; r <= maxRing; r++) {
    for (let dj = -r; dj <= r; dj++) {
      for (let di = -r; di <= r; di++) {
        if (Math.max(Math.abs(di), Math.abs(dj)) !== r) continue;
        const i = c.i + di, j = c.j + dj;
        if (i >= 0 && j >= 0 && i < grid.cols && j < grid.rows && grid.data[j * grid.cols + i] !== 0) return { i, j };
      }
    }
  }
  return null;
}
