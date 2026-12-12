// The shapes the page's particles take. Every shape holds the same number of
// particles, so any two can be morphed into each other. A particle has a
// position in the shape's own space (1 unit is the shape's scale on screen),
// a colour with alpha, a size (a radius in the same units) and a kind that
// tells the shader how to light and move it. Particles a shape has no use for
// become faint dust around it, or go invisible.
//
// Everything here is plain math on arrays, so it is tested without a browser.

import { fibonacciSphere, mulberry32 } from "../../../panel/src/gl/common.ts";

export const KIND = {
  /** Drawn as given. */
  flat: 0,
  /** A point on the logo's sphere: bigger and brighter towards the viewer. */
  sphere: 1,
  /** A point on the logo's ring: lit like the logo, and hidden behind the sphere. */
  ring: 2,
  /** A request flowing from the app to the API: x is where it starts, y its lane, z its speed. */
  flow: 3,
  /** A request that a module breaks on its way: it stops at Vulna and fades. */
  broken: 4,
  /** A point of a solid 3D shape, gently lit by depth. */
  solid: 5,
} as const;

export type Rgb = readonly [number, number, number];

export interface Palette {
  accent: Rgb;
  accentMid: Rgb;
  danger: Rgb;
  lime: Rgb;
  ink: Rgb;
}

export interface Shape {
  count: number;
  /** xyz per particle. */
  pos: Float32Array;
  /** rgba per particle, 0..1. */
  color: Float32Array;
  /** size, kind per particle. */
  misc: Float32Array;
  /** Ring particles closer than this to the centre, and behind it, are hidden (0: no sphere). */
  occluder: number;
  /** How far the shape reaches from its centre, in its own units: half width, half height. */
  half: readonly [number, number];
}

export function emptyShape(count: number, half: readonly [number, number] = [1, 1]): Shape {
  return {
    count,
    pos: new Float32Array(count * 3),
    color: new Float32Array(count * 4),
    misc: new Float32Array(count * 2),
    occluder: 0,
    half,
  };
}

function put(
  s: Shape,
  i: number,
  x: number,
  y: number,
  z: number,
  rgb: Rgb,
  alpha: number,
  size: number,
  kind: number,
): void {
  s.pos[i * 3] = x;
  s.pos[i * 3 + 1] = y;
  s.pos[i * 3 + 2] = z;
  s.color[i * 4] = rgb[0];
  s.color[i * 4 + 1] = rgb[1];
  s.color[i * 4 + 2] = rgb[2];
  s.color[i * 4 + 3] = alpha;
  s.misc[i * 2] = size;
  s.misc[i * 2 + 1] = kind;
}

/** Faint specks in a loose cloud around a shape, for particles it has no use for. */
function fillDust(
  s: Shape,
  from: number,
  rand: () => number,
  rgb: Rgb,
  inner: number,
  outer: number,
  alpha = 0.1,
): void {
  for (let i = from; i < s.count; i++) {
    const a = rand() * Math.PI * 2;
    const r = inner + (outer - inner) * Math.sqrt(rand());
    put(
      s,
      i,
      Math.cos(a) * r,
      Math.sin(a) * r * 0.62,
      (rand() - 0.5) * 0.4,
      rgb,
      alpha * (0.4 + rand() * 0.6),
      0.0035 + rand() * 0.003,
      KIND.solid,
    );
  }
}

// ---------------------------------------------------------------- the logo

/**
 * The logo's numbers, from scripts/brand/generate.py: a sphere of 150 points
 * tilted 24°, and a ring of three rows (104, 130 and 146 units out) inclined
 * 18° and rolled -16°, all in the 320 × 256 space the logo is drawn in.
 */
export const LOGO = {
  cx: 160,
  cy: 128,
  radius: 74,
  points: 150,
  size: 2.7,
  tilt: 24,
  incl: 18,
  roll: -16,
  rings: [
    { rad: 104, n: 52, size: 2.4, op: 0.7, phase: 0 },
    { rad: 130, n: 66, size: 3, op: 1, phase: 0 },
    { rad: 146, n: 74, size: 2.6, op: 1, phase: 0.04 },
  ],
  /** One unit of the particle shape is the outer ring's radius. */
  unit: 146,
} as const;

/** The logo's dots in the logo's own space (y down, z towards the viewer), lit as the SVG lights them. */
export interface LogoDot {
  x: number;
  y: number;
  z: number;
  r: number;
  op: number;
  ring: boolean;
}

function spherePoint(i: number, n: number, tilt: number): [number, number, number] {
  const golden = Math.PI * (3 - Math.sqrt(5));
  const t = (tilt * Math.PI) / 180;
  const y = 1 - (2 * (i + 0.5)) / n;
  const rr = Math.sqrt(1 - y * y);
  const x = rr * Math.cos(golden * i);
  const z = rr * Math.sin(golden * i);
  return [x, y * Math.cos(t) - z * Math.sin(t), y * Math.sin(t) + z * Math.cos(t)];
}

function ringPoint(rad: number, th: number): [number, number, number] {
  const x0 = rad * Math.cos(th);
  const z0 = rad * Math.sin(th);
  const i = (LOGO.incl * Math.PI) / 180;
  const y = z0 * Math.sin(i);
  const z = z0 * Math.cos(i);
  const p = (LOGO.roll * Math.PI) / 180;
  return [x0 * Math.cos(p) - y * Math.sin(p), x0 * Math.sin(p) + y * Math.cos(p), z];
}

/** The 342 dots of the full-size mark, exactly where generate.py puts them. */
export function logoDots(): LogoDot[] {
  const out: LogoDot[] = [];
  for (let i = 0; i < LOGO.points; i++) {
    const [x, y, z] = spherePoint(i, LOGO.points, LOGO.tilt);
    const depth = (z + 1) / 2;
    out.push({
      x: LOGO.cx + x * LOGO.radius,
      y: LOGO.cy + y * LOGO.radius,
      z: z * LOGO.radius,
      r: LOGO.size * (0.33 + depth),
      op: 0.25 + 0.75 * depth,
      ring: false,
    });
  }
  for (const ring of LOGO.rings) {
    for (let k = 0; k < ring.n; k++) {
      const [x, y, z] = ringPoint(ring.rad, (2 * Math.PI * k) / ring.n + ring.phase);
      const depth = (z / ring.rad + 1) / 2;
      out.push({
        x: LOGO.cx + x,
        y: LOGO.cy + y,
        z,
        r: ring.size * (0.75 + 0.5 * depth),
        op: ring.op * (0.45 + 0.55 * depth),
        ring: true,
      });
    }
  }
  return out;
}

/** Whether the SVG leaves a dot out: ring dots behind the sphere. */
export function hiddenInLogo(d: LogoDot): boolean {
  return d.ring && d.z < 0 && Math.hypot(d.x - LOGO.cx, d.y - LOGO.cy) < LOGO.radius + 3;
}

/** The box around the dots the SVG shows, in logo units. */
export function logoBox(): { x0: number; y0: number; x1: number; y1: number } {
  const shown = logoDots().filter((d) => !hiddenInLogo(d));
  return {
    x0: Math.min(...shown.map((d) => d.x - d.r)),
    y0: Math.min(...shown.map((d) => d.y - d.r)),
    x1: Math.max(...shown.map((d) => d.x + d.r)),
    y1: Math.max(...shown.map((d) => d.y + d.r)),
  };
}

/** The axis the logo's ring turns around, in the logo's space. */
export function ringAxis(): [number, number, number] {
  const u = ringPoint(1, 0);
  const v = ringPoint(1, Math.PI / 2);
  const n: [number, number, number] = [
    u[1] * v[2] - u[2] * v[1],
    u[2] * v[0] - u[0] * v[2],
    u[0] * v[1] - u[1] * v[0],
  ];
  const len = Math.hypot(...n);
  return [n[0] / len, n[1] / len, n[2] / len];
}

/**
 * The logo as particles: its 342 dots first, unlit (the shader lights them by
 * depth the way the SVG does, so at rest the two match), then finer dots on
 * the same sphere and ring rows, then a faint disc of dust in the ring's plane.
 */
export function saturn(count: number, palette: Palette, seed = 7): Shape {
  const s = emptyShape(count, [1.04, 0.62]);
  const u = LOGO.unit;
  s.occluder = (LOGO.radius + 3) / u;
  const rand = mulberry32(seed);
  let i = 0;
  for (let k = 0; k < LOGO.points && i < count; k++, i++) {
    const [x, y, z] = spherePoint(k, LOGO.points, LOGO.tilt);
    const r = LOGO.radius / u;
    put(s, i, x * r, y * r, z * r, palette.accent, 1, LOGO.size / u, KIND.sphere);
  }
  for (const ring of LOGO.rings) {
    for (let k = 0; k < ring.n && i < count; k++, i++) {
      const [x, y, z] = ringPoint(ring.rad, (2 * Math.PI * k) / ring.n + ring.phase);
      put(s, i, x / u, y / u, z / u, palette.accent, ring.op, ring.size / u, KIND.ring);
    }
  }
  const fineSphere = Math.min(count - i, Math.round(count * 0.16));
  for (let k = 0; k < fineSphere; k++, i++) {
    const [x, y, z] = spherePoint(k, fineSphere, LOGO.tilt + 7);
    const r = (LOGO.radius - 1.5) / u;
    put(s, i, x * r, y * r, z * r, palette.accent, 0.3, 0.75 / u, KIND.sphere);
  }
  const fineRing = Math.min(count - i, Math.round(count * 0.18));
  for (let k = 0; k < fineRing; k++, i++) {
    const row = LOGO.rings[k % 3] ?? LOGO.rings[0];
    const rad = row.rad + (rand() - 0.5) * 7;
    const [x, y, z] = ringPoint(rad, rand() * Math.PI * 2);
    put(s, i, x / u, y / u, z / u, palette.accent, 0.28, 0.7 / u, KIND.ring);
  }
  for (; i < count; i++) {
    const rad = (155 + rand() * 120) / u;
    const [x, y, z] = ringPoint(rad * u, rand() * Math.PI * 2);
    put(s, i, x / u, y / u, z / u, palette.accent, 0.05 + rand() * 0.05, 0.5 / u, KIND.ring);
  }
  return s;
}

// ------------------------------------------------------- the Monitor's sphere

/** Where the filaments meet in the Monitor's sphere, as the panel draws it. */
export const MONITOR_CORE = [-0.62, 0.02, 0] as const;

/** A shell of points with a fan of filaments meeting in a core, like the panel's Monitor. */
export function monitorSphere(count: number, palette: Palette, seed = 11): Shape {
  const s = emptyShape(count, [1, 1]);
  const rand = mulberry32(seed);
  const shell = Math.round(count * 0.42);
  const lattice = fibonacciSphere(shell);
  let i = 0;
  for (; i < shell; i++) {
    const x = lattice[i * 3] ?? 0;
    const y = lattice[i * 3 + 1] ?? 0;
    const z = lattice[i * 3 + 2] ?? 0;
    put(s, i, x, y, z, palette.accent, 0.55, 0.006 + rand() * 0.004, KIND.solid);
  }
  const filaments = Math.round(count * 0.48);
  const [cx, cy, cz] = MONITOR_CORE;
  for (let k = 0; k < filaments && i < count; k++, i++) {
    const end = Math.floor(rand() * shell);
    const ex = lattice[end * 3] ?? 0;
    const ey = lattice[end * 3 + 1] ?? 0;
    const ez = lattice[end * 3 + 2] ?? 0;
    // More points close to the core, so the fan glows where it meets.
    const t = Math.pow(rand(), 1.8);
    put(
      s,
      i,
      cx + (ex - cx) * t,
      cy + (ey - cy) * t,
      cz + (ez - cz) * t,
      palette.accent,
      0.75 - 0.5 * t,
      0.004 + 0.003 * (1 - t),
      KIND.solid,
    );
  }
  fillDust(s, i, rand, palette.accent, 1.05, 1.6, 0.12);
  return s;
}

// --------------------------------------------------------------- the screen

/** Colours sampled from a picture, one per cell of a grid. */
export interface Picture {
  cols: number;
  rows: number;
  /** rgba per cell, 0..255. */
  rgba: Uint8ClampedArray;
}

/** The grid that fits the most cells of a picture's shape into `count` particles. */
export function gridFor(count: number, aspect: number): { cols: number; rows: number } {
  let cols = Math.max(1, Math.floor(Math.sqrt(count * aspect)));
  let rows = Math.max(1, Math.round(cols / aspect));
  while (cols * rows > count && cols > 1) {
    cols -= 1;
    rows = Math.max(1, Math.round(cols / aspect));
  }
  return { cols, rows };
}

/**
 * A picture as a mosaic of particles, one per cell, coloured like the cell.
 * One unit is the picture's width, so it is `rows / cols` tall.
 */
export function screen(count: number, picture: Picture, seed = 13): Shape {
  const { cols, rows } = picture;
  const tall = rows / cols;
  const s = emptyShape(count, [0.5, tall / 2]);
  const rand = mulberry32(seed);
  const cell = 1 / cols;
  let i = 0;
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols && i < count; c++, i++) {
      const o = (r * cols + c) * 4;
      const rgb: Rgb = [
        (picture.rgba[o] ?? 0) / 255,
        (picture.rgba[o + 1] ?? 0) / 255,
        (picture.rgba[o + 2] ?? 0) / 255,
      ];
      put(
        s,
        i,
        (c + 0.5) * cell - 0.5,
        (r + 0.5) * cell - tall / 2,
        0,
        rgb,
        1,
        cell * 0.56,
        KIND.flat,
      );
    }
  }
  // Leftovers wait, unseen, inside the picture.
  for (; i < count; i++) {
    put(s, i, rand() - 0.5, (rand() - 0.5) * tall, 0, [0, 0, 0], 0, cell * 0.3, KIND.flat);
  }
  return s;
}

// ---------------------------------------------------------------- outlines

/** An alpha mask, such as an icon drawn on a canvas: one byte per pixel. */
export interface Mask {
  width: number;
  height: number;
  alpha: Uint8ClampedArray;
}

/** The pixels of a mask that are drawn, as x, y pairs. */
export function maskPixels(mask: Mask, threshold = 110): Uint16Array {
  const hits: number[] = [];
  for (let y = 0; y < mask.height; y++) {
    for (let x = 0; x < mask.width; x++) {
      if ((mask.alpha[y * mask.width + x] ?? 0) > threshold) hits.push(x, y);
    }
  }
  return Uint16Array.from(hits);
}

/**
 * A drawn mask as particles: most of them on its strokes, with a little depth
 * so it turns like an object, and the rest as dust around it. The mask's
 * longer side spans one unit.
 */
export function outline(count: number, mask: Mask, rgb: Rgb, seed = 17, share = 0.72): Shape {
  const side = Math.max(mask.width, mask.height);
  const half: [number, number] = [mask.width / side / 2, mask.height / side / 2];
  const s = emptyShape(count, half);
  const rand = mulberry32(seed);
  const hits = maskPixels(mask);
  const n = hits.length / 2;
  const used = n === 0 ? 0 : Math.round(count * share);
  let i = 0;
  for (; i < used; i++) {
    const k = Math.floor(rand() * n);
    const px = (hits[k * 2] ?? 0) + rand();
    const py = (hits[k * 2 + 1] ?? 0) + rand();
    put(
      s,
      i,
      px / side - half[0],
      py / side - half[1],
      (rand() - 0.5) * 0.05,
      rgb,
      0.55 + rand() * 0.45,
      0.0045 + rand() * 0.0035,
      KIND.solid,
    );
  }
  fillDust(s, i, rand, rgb, 0.62, 1.15, 0.12);
  return s;
}

// --------------------------------------------------------- the request path

/** Where the app, Vulna and the API stand on the request path, in its units. */
export const FLOW = { app: -0.78, vulna: 0, api: 0.78, from: -0.58, to: 0.58 } as const;

/**
 * The request path: the app's phone on the left, Vulna's sphere in the middle,
 * the API's server on the right, and requests flowing between them. Some
 * requests break at Vulna and never reach the API.
 */
export function requestPath(
  count: number,
  phone: Mask,
  server: Mask,
  palette: Palette,
  seed = 19,
): Shape {
  const s = emptyShape(count, [1, 0.34]);
  const rand = mulberry32(seed);
  const icon = (mask: Mask, cx: number, n: number, start: number) => {
    const hits = maskPixels(mask);
    const m = hits.length / 2;
    const side = Math.max(mask.width, mask.height);
    const scale = 0.36 / side;
    let i = start;
    for (let k = 0; k < n && m > 0; k++, i++) {
      const p = Math.floor(rand() * m);
      put(
        s,
        i,
        cx + ((hits[p * 2] ?? 0) + rand() - mask.width / 2) * scale,
        ((hits[p * 2 + 1] ?? 0) + rand() - mask.height / 2) * scale,
        (rand() - 0.5) * 0.04,
        palette.accent,
        0.6 + rand() * 0.4,
        0.005 + rand() * 0.003,
        KIND.solid,
      );
    }
    return i;
  };
  let i = icon(phone, FLOW.app, Math.round(count * 0.17), 0);
  const ball = Math.round(count * 0.13);
  const lattice = fibonacciSphere(ball);
  for (let k = 0; k < ball; k++, i++) {
    const r = 0.13;
    put(
      s,
      i,
      FLOW.vulna + (lattice[k * 3] ?? 0) * r,
      (lattice[k * 3 + 1] ?? 0) * r,
      (lattice[k * 3 + 2] ?? 0) * r,
      palette.accent,
      0.85,
      0.006,
      KIND.solid,
    );
  }
  i = icon(server, FLOW.api, Math.round(count * 0.17), i);
  const flowing = Math.round(count * 0.3);
  for (let k = 0; k < flowing; k++, i++) {
    put(s, i, rand(), (rand() - 0.5) * 0.05, rand(), palette.accent, 0.7, 0.004, KIND.flow);
  }
  const broken = Math.round(count * 0.05);
  for (let k = 0; k < broken; k++, i++) {
    put(s, i, rand(), (rand() - 0.5) * 0.05, rand(), palette.danger, 0.9, 0.0055, KIND.broken);
  }
  fillDust(s, i, rand, palette.accent, 0.9, 1.3, 0.08);
  return s;
}

// --------------------------------------------------------------- a scenario

export interface Block {
  start: number;
  end: number;
  module: string;
}

/** How good the connection is, 0..1, at a moment of a scenario. */
export function signalAt(blocks: readonly Block[], ms: number): number {
  const on = blocks.filter((b) => ms >= b.start && ms < b.end).map((b) => b.module);
  if (on.includes("offline")) return 0.03;
  if (on.includes("bandwidth")) return 0.36;
  if (on.includes("latency")) return 0.55;
  if (on.includes("error") || on.includes("drop") || on.includes("timeout")) return 0.6;
  return 0.92;
}

/**
 * A scenario's connection over time, as a field of dots: columns as tall as
 * the signal, with a brighter edge on top. Moments with no network at all
 * show as a red-orange line along the bottom. x runs from -1 (the start) to
 * 1 (the end); the baseline sits at y = 0.3 and full signal at y = -0.3.
 */
export function signalField(
  count: number,
  blocks: readonly Block[],
  lengthMs: number,
  palette: Palette,
  seed = 23,
): Shape {
  const s = emptyShape(count, [1, 0.34]);
  const rand = mulberry32(seed);
  const top = (x: number) => 0.3 - 0.6 * signalAt(blocks, ((x + 1) / 2) * lengthMs);
  const edge = Math.round(count * 0.16);
  let i = 0;
  for (let k = 0; k < edge; k++, i++) {
    const x = rand() * 2 - 1;
    const sig = signalAt(blocks, ((x + 1) / 2) * lengthMs);
    const dead = sig < 0.1;
    put(
      s,
      i,
      x,
      top(x) + (rand() - 0.5) * 0.012,
      (rand() - 0.5) * 0.02,
      dead ? palette.danger : palette.accent,
      dead ? 0.9 : 0.85,
      0.0045,
      KIND.solid,
    );
  }
  const fill = Math.round(count * 0.66);
  for (let k = 0; k < fill; k++, i++) {
    const x = rand() * 2 - 1;
    const y0 = top(x);
    const y = y0 + (0.3 - y0) * Math.pow(rand(), 0.8);
    const depth = (y - y0) / Math.max(0.01, 0.3 - y0);
    put(
      s,
      i,
      x,
      y,
      (rand() - 0.5) * 0.03,
      palette.accentMid,
      0.62 - 0.4 * depth,
      0.0038,
      KIND.solid,
    );
  }
  fillDust(s, i, rand, palette.accent, 1.05, 1.35, 0.06);
  return s;
}

// --------------------------------------------------------------------- dust

/**
 * Specks spread over a box (one unit is the box's longer side), like stars:
 * the shape for sections busy with recordings, and where the opening starts.
 */
export function stars(
  count: number,
  aspect: number,
  palette: Palette,
  bright = 0.35,
  seed = 29,
): Shape {
  const wide = aspect >= 1;
  const half: [number, number] = wide ? [0.5, 0.5 / aspect] : [0.5 * aspect, 0.5];
  const s = emptyShape(count, half);
  const rand = mulberry32(seed);
  for (let i = 0; i < count; i++) {
    const tint = rand() < 0.08 ? palette.lime : palette.accent;
    // Most specks are faint and small; a few are brighter, and some sit out.
    const lit = rand() < 0.55 ? bright * (0.12 + 0.88 * rand() * rand() * rand()) : 0;
    put(
      s,
      i,
      (rand() * 2 - 1) * half[0],
      (rand() * 2 - 1) * half[1],
      rand() - 0.5,
      tint,
      lit,
      0.00045 + rand() * rand() * 0.001,
      KIND.solid,
    );
  }
  return s;
}
