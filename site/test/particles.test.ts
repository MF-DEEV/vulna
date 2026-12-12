import { describe, expect, test } from "bun:test";

import presets from "../src/data/presets.json";
import { IDENTITY, dragTurn, multiply, rotation } from "../src/particles/engine.ts";
import { blendSky, resolveSky } from "../src/particles/nebula.ts";
import { LOOKS, SECTIONS } from "../src/particles/presets.ts";
import {
  KIND,
  LOGO,
  type Mask,
  type Palette,
  type Shape,
  gridFor,
  hiddenInLogo,
  logoBox,
  logoDots,
  maskPixels,
  monitorSphere,
  outline,
  requestPath,
  ringAxis,
  saturn,
  screen,
  signalAt,
  signalField,
  stars,
} from "../src/particles/shapes.ts";

const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();
const css = await Bun.file(new URL("../src/styles/site.css", import.meta.url)).text();

const palette: Palette = {
  accent: [0.45, 0.9, 0.93],
  accentMid: [0.25, 0.55, 0.6],
  danger: [1, 0.43, 0.35],
  lime: [0.9, 0.97, 0.42],
  ink: [0.07, 0.08, 0.1],
};

/** A mask with a filled square in the middle. */
function square(size = 40): Mask {
  const alpha = new Uint8ClampedArray(size * size);
  for (let y = 10; y < 30; y++) for (let x = 10; x < 30; x++) alpha[y * size + x] = 255;
  return { width: size, height: size, alpha };
}

function wellFormed(shape: Shape, count: number): void {
  expect(shape.count).toBe(count);
  expect(shape.pos).toHaveLength(count * 3);
  expect(shape.color).toHaveLength(count * 4);
  expect(shape.misc).toHaveLength(count * 2);
  for (const v of shape.pos) expect(Number.isFinite(v)).toBe(true);
  for (const v of shape.color) {
    expect(v).toBeGreaterThanOrEqual(0);
    expect(v).toBeLessThanOrEqual(1);
  }
  const kinds = new Set<number>(Object.values(KIND));
  for (let i = 0; i < count; i++) {
    expect(shape.misc[i * 2]).toBeGreaterThan(0);
    expect(kinds.has(shape.misc[i * 2 + 1] ?? -1)).toBe(true);
  }
}

describe("the logo", () => {
  test("has the mark's 342 dots, lit as generate.py lights them", () => {
    const dots = logoDots();
    expect(dots).toHaveLength(150 + 52 + 66 + 74);
    for (const d of dots) {
      expect(d.op).toBeGreaterThan(0);
      expect(d.op).toBeLessThanOrEqual(1);
    }
    // Some ring dots hide behind the sphere, as in the SVG.
    expect(dots.filter(hiddenInLogo).length).toBeGreaterThan(10);
    expect(dots.filter((d) => !d.ring).some(hiddenInLogo)).toBe(false);
  });

  test("fills the mark's box, which is wider than tall", () => {
    const box = logoBox();
    expect(box.x0).toBeLessThan(LOGO.cx);
    expect(box.x1).toBeGreaterThan(LOGO.cx);
    expect(box.x1 - box.x0).toBeGreaterThan(box.y1 - box.y0);
  });

  test("turns around a unit axis that stands out of the ring", () => {
    const [x, y, z] = ringAxis();
    expect(Math.hypot(x, y, z)).toBeCloseTo(1, 6);
    // The ring is seen nearly edge-on, so its axis points mostly up the screen.
    expect(Math.abs(y)).toBeGreaterThan(Math.abs(z));
  });

  test("puts the 342 dots first, at the logo's positions in its units", () => {
    const s = saturn(3000, palette);
    wellFormed(s, 3000);
    const dots = logoDots();
    for (let i = 0; i < dots.length; i++) {
      const d = dots[i];
      if (!d) continue;
      expect(s.pos[i * 3]).toBeCloseTo((d.x - LOGO.cx) / LOGO.unit, 5);
      expect(s.pos[i * 3 + 1]).toBeCloseTo((d.y - LOGO.cy) / LOGO.unit, 5);
      expect(s.misc[i * 2 + 1]).toBe(d.ring ? KIND.ring : KIND.sphere);
    }
    expect(s.occluder).toBeCloseTo((LOGO.radius + 3) / LOGO.unit, 6);
  });
});

describe("shapes", () => {
  test("every shape has the same number of well-formed particles", () => {
    const n = 2400;
    const mask = square();
    const tunnel = presets.find((p) => p.id === "preset:subway-tunnel")?.blocks ?? [];
    const picture = { cols: 4, rows: 3, rgba: new Uint8ClampedArray(4 * 3 * 4).fill(128) };
    for (const shape of [
      saturn(n, palette),
      monitorSphere(n, palette),
      outline(n, mask, palette.accent),
      requestPath(n, mask, mask, palette),
      signalField(n, tunnel, 60_000, palette),
      screen(n, picture),
      stars(n, 16 / 9, palette),
    ]) {
      wellFormed(shape, n);
    }
  });

  test("a mosaic lays one particle per cell, coloured like the cell", () => {
    const rgba = new Uint8ClampedArray([255, 0, 0, 255, 0, 255, 0, 255]);
    const s = screen(10, { cols: 2, rows: 1, rgba });
    expect(s.color[0]).toBe(1);
    expect(s.color[1]).toBe(0);
    expect(s.color[5]).toBe(1);
    expect(s.pos[0]).toBeCloseTo(-0.25, 6);
    expect(s.pos[3]).toBeCloseTo(0.25, 6);
    // The leftovers are there, unseen.
    for (let i = 2; i < 10; i++) expect(s.color[i * 4 + 3]).toBe(0);
  });

  test("a grid fits the picture's shape into the particles there are", () => {
    for (const [count, aspect] of [
      [9000, 1200 / 834],
      [4200, 1200 / 834],
      [100, 3],
      [5, 0.5],
    ] as const) {
      const { cols, rows } = gridFor(count, aspect);
      expect(cols * rows).toBeLessThanOrEqual(count);
      expect(cols).toBeGreaterThan(0);
      expect(rows).toBeGreaterThan(0);
    }
    const { cols, rows } = gridFor(9000, 1200 / 834);
    expect(cols / rows).toBeCloseTo(1200 / 834, 1);
  });

  test("an outline lands on the mask's drawn pixels", () => {
    const mask = square();
    expect(maskPixels(mask)).toHaveLength(20 * 20 * 2);
    const s = outline(1000, mask, palette.accent, 1, 1);
    for (let i = 0; i < 1000; i++) {
      // The square spans 10..30 of 40 pixels: -0.25..0.25 in the shape's units.
      expect(Math.abs(s.pos[i * 3] ?? 9)).toBeLessThanOrEqual(0.26);
      expect(Math.abs(s.pos[i * 3 + 1] ?? 9)).toBeLessThanOrEqual(0.26);
    }
  });

  test("an empty mask leaves only dust", () => {
    const s = outline(
      200,
      { width: 4, height: 4, alpha: new Uint8ClampedArray(16) },
      palette.accent,
    );
    wellFormed(s, 200);
  });

  test("the subway tunnel's signal drops to nothing in the tunnel and comes back as 3G", () => {
    const tunnel = presets.find((p) => p.id === "preset:subway-tunnel")?.blocks ?? [];
    expect(signalAt(tunnel, 10_000)).toBeGreaterThan(0.8);
    expect(signalAt(tunnel, 35_000)).toBeLessThan(0.1);
    const g3 = signalAt(tunnel, 50_000);
    expect(g3).toBeGreaterThan(0.1);
    expect(g3).toBeLessThan(0.8);
  });
});

describe("sections", () => {
  test("every section of the page has a look, in page order", () => {
    const ids = [...page.matchAll(/<section class="[^"]+" id="([^"]+)"/g)].map((m) => m[1]);
    expect(ids).toEqual(SECTIONS);
    expect(SECTIONS.length).toBeGreaterThan(5);
  });

  test("sections whose particles take a shape say where", () => {
    for (const id of SECTIONS) {
      const start = page.indexOf(`id="${id}"`);
      const end = page.indexOf("</section>", start);
      const html = page.slice(start, end);
      if (LOOKS[id].shape === "stars") continue;
      expect(html).toContain("data-shape");
    }
  });

  test("the recordings the particles become are the hero's and the Monitor's", () => {
    expect(page.match(/data-cover/g)).toHaveLength(2);
    const top = page.slice(page.indexOf('id="top"'), page.indexOf('id="monitor"'));
    expect(top).toContain("data-cover");
  });

  test("each sky blends into the next", () => {
    const color = () => [1, 1, 1] as const;
    const a = resolveSky(LOOKS.top.sky, color);
    const b = resolveSky(LOOKS.modules.sky, color);
    expect(blendSky(a, b, 0)).toEqual(a);
    const mid = blendSky(a, b, 0.5);
    expect(mid.density).toBeCloseTo((a.density + b.density) / 2, 6);
    expect(blendSky(a, b, 1).body[0]).toBeCloseTo(b.body[0], 6);
  });

  test("the canvases sit behind the page, and the opening above it", () => {
    expect(page).toContain('<canvas class="sky" aria-hidden="true"></canvas>');
    expect(page).toContain('<canvas class="particles" aria-hidden="true"></canvas>');
    expect(css).toMatch(/\.sky \{\s*z-index: -2;/);
    expect(css).toMatch(/\.particles \{\s*z-index: -1;/);
    expect(css).toContain("html.is-intro .particles");
  });

  test("no numbered labels or dashes in the page's text", () => {
    expect(page).not.toMatch(/[—–]/);
    expect(page).not.toMatch(/class="(?:eyebrow|idx)"/);
    expect(page).not.toMatch(/>\s*0\d\s*</);
  });
});

describe("rotations", () => {
  test("a turn and its reverse cancel out", () => {
    const axis = ringAxis();
    const m = multiply(rotation(axis, -0.7), rotation(axis, 0.7));
    m.forEach((v, i) => {
      expect(v).toBeCloseTo(IDENTITY[i] ?? 0, 6);
    });
  });

  test("a quarter turn about y takes x to -z", () => {
    const m = rotation([0, 1, 0], Math.PI / 2);
    // Column-major: the first column is where x goes.
    expect(m[0]).toBeCloseTo(0, 6);
    expect(m[2]).toBeCloseTo(-1, 6);
  });

  test("dragging the logo moves its front the way the pointer goes", () => {
    // The point of the sphere facing the viewer, in the page's space (y down).
    const front = [0, 0, 1] as const;
    const apply = (m: readonly number[]) => [
      (m[0] ?? 0) * front[0] + (m[3] ?? 0) * front[1] + (m[6] ?? 0) * front[2],
      (m[1] ?? 0) * front[0] + (m[4] ?? 0) * front[1] + (m[7] ?? 0) * front[2],
    ];
    const down = dragTurn(0, 40);
    const [, y] = apply(rotation([1, 0, 0], down.pitch));
    expect(y).toBeGreaterThan(0);
    const right = dragTurn(40, 0);
    const [x] = apply(rotation([0, 1, 0], right.yaw));
    expect(x).toBeGreaterThan(0);
  });
});
