// Ties the particles and the sky to the page. Each section names the shape
// its particles take and where (an element marked data-shape), and has a sky
// of its own. While a section's shape is centred on screen it holds; between
// two sections the scroll position drives the morph from one to the next,
// and the two skies blend. A section's recording marked data-cover is the
// real thing its particles stand for: it fades out as they leave it and in
// as they arrive, so the particles seem to become the recording.

import { frame, cancelFrame, type FrameData } from "motion";

import braces from "@tabler/icons/outline/braces.svg" with { type: "text" };
import check from "@tabler/icons/outline/circle-check.svg" with { type: "text" };
import clockIcon from "@tabler/icons/outline/clock-hour-4.svg" with { type: "text" };
import phone from "@tabler/icons/outline/device-mobile.svg" with { type: "text" };
import gauge from "@tabler/icons/outline/gauge.svg" with { type: "text" };
import hourglass from "@tabler/icons/outline/hourglass.svg" with { type: "text" };
import scissors from "@tabler/icons/outline/scissors.svg" with { type: "text" };
import server from "@tabler/icons/outline/server-2.svg" with { type: "text" };
import wifiOff from "@tabler/icons/outline/wifi-off.svg" with { type: "text" };

import { webglAvailable } from "../../../panel/src/gl/common.ts";
import presets from "../data/presets.json";
import {
  type Engine,
  type Frame,
  IDENTITY,
  type Mat3,
  type Placement,
  createEngine,
  dragTurn,
  multiply,
  rotation,
} from "./engine.ts";
import { type Nebula, type NebulaState, blendSky, createNebula, resolveSky } from "./nebula.ts";
import { LOOKS, SECTIONS, type SectionId, type ShapeName } from "./presets.ts";
import {
  type Palette,
  type Rgb,
  type Shape,
  gridFor,
  monitorSphere,
  outline,
  requestPath,
  ringAxis,
  saturn,
  screen,
  signalField,
  stars,
} from "./shapes.ts";
import { iconMask, pictureOf, textMask } from "./sources.ts";

const reduced = matchMedia("(prefers-reduced-motion: reduce)");

/** The icon each module's particles draw. Error draws "500" instead, in text. */
const MODULE_ICONS: Record<string, string> = {
  latency: clockIcon,
  bandwidth: gauge,
  timeout: hourglass,
  drop: scissors,
  offline: wifiOff,
  mutate: braces,
};

function hexRgb(hex: string): Rgb {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  const n = m?.[1] ? parseInt(m[1], 16) : 0;
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

function token(name: string): Rgb {
  return hexRgb(getComputedStyle(document.documentElement).getPropertyValue(name));
}

const smooth = (a: number, b: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};

interface Slot {
  id: SectionId;
  look: ShapeName;
  section: HTMLElement;
  /** The element the shape stands in; the section itself for stars. */
  el: HTMLElement;
  cover: HTMLElement | null;
  /** Where in the element the shape's centre goes, and its scale as a share of the width. */
  at: readonly [number, number, number] | null;
  /** The element's box in page coordinates, from the last measure. */
  box: { x: number; y: number; w: number; h: number };
  anchor: number;
}

export interface Scene {
  /** The particles follow `fn` instead of the scroll until it returns null. */
  takeOver(fn: ((time: number) => Frame | null) | null): void;
  /** Where a section's shape stands right now. */
  placement(id: SectionId, time: number): Placement;
  shape(id: SectionId): Shape;
  /** Specks over the whole window, `bright` as bright as the opening wants. */
  scatter(bright: number): Shape;
  viewport(): Placement;
  saturn: Shape;
  /** Resolves when the recording the hero builds is ready to be drawn. */
  ready: Promise<void>;
  covers: HTMLElement[];
  palette: Palette;
}

/** Puts the page in its still look: CSS skies, recordings shown, no canvases. */
export function stillPage(): void {
  document.documentElement.classList.add("no-gl");
  document.documentElement.classList.remove("is-intro");
  document.querySelector("[data-intro]")?.remove();
  for (const el of document.querySelectorAll<HTMLElement>("[data-cover]")) {
    el.style.opacity = "";
    el.removeAttribute("data-dormant");
    el.dispatchEvent(new Event("clip:refresh"));
  }
  // Whatever was holding the page still (the opening) lets go.
  document.dispatchEvent(new Event("scene:still"));
}

export function mountScene(root: HTMLElement): Scene | null {
  const skyCanvas = root.querySelector<HTMLCanvasElement>(".sky");
  const dotsCanvas = root.querySelector<HTMLCanvasElement>(".particles");
  if (!skyCanvas || !dotsCanvas || !webglAvailable()) {
    stillPage();
    return null;
  }

  let engine: Engine;
  let nebula: Nebula;
  const count = innerWidth < 760 ? 4200 : 9000;
  try {
    engine = createEngine(dotsCanvas, count);
    nebula = createNebula(skyCanvas, token("--bg"));
  } catch {
    stillPage();
    return null;
  }

  const palette: Palette = {
    accent: token("--accent"),
    accentMid: token("--accent-mid"),
    danger: token("--danger"),
    lime: token("--lime"),
    ink: token("--bg"),
  };
  const skies = new Map<SectionId, NebulaState>(
    SECTIONS.map((id) => [id, resolveSky(LOOKS[id].sky, token)]),
  );

  // The shapes, made once.
  const tunnel = presets.find((p) => p.id === "preset:subway-tunnel")?.blocks ?? [];
  const shapes = new Map<string, Shape>();
  shapes.set("saturn", saturn(count, palette));
  shapes.set("monitor", monitorSphere(count, palette));
  shapes.set("path", requestPath(count, iconMask(phone), iconMask(server), palette));
  shapes.set("signal", signalField(count, tunnel, 60_000, palette));
  shapes.set("check", outline(count, iconMask(check, 200), palette.accent));
  for (const [id, svg] of Object.entries(MODULE_ICONS)) {
    shapes.set(`module:${id}`, outline(count, iconMask(svg, 200), palette.accent));
  }
  shapes.set("module:error", outline(count, iconMask(hourglass), palette.danger));
  void document.fonts.load('500 120px "Unbounded"').then(
    () => {
      shapes.set(
        "module:error",
        outline(count, textMask("500", 500, '"Unbounded"', 140), palette.danger, 31, 0.8),
      );
    },
    () => undefined,
  );
  let aspect = innerWidth / innerHeight;
  shapes.set("stars", stars(count, aspect, palette));
  const dim = () => {
    shapes.set("stars", stars(count, aspect, palette));
  };

  // The hero's recording, as a mosaic, once its poster has loaded.
  const heroShot = document.querySelector<HTMLImageElement>("#top [data-cover] img");
  shapes.set("screen", shapes.get("stars") ?? stars(count, aspect, palette));
  const ready = (async () => {
    if (!heroShot) return;
    const ratio = (heroShot.naturalWidth || 1200) / (heroShot.naturalHeight || 834);
    const { cols, rows } = gridFor(Math.round(count * 0.92), ratio);
    try {
      shapes.set(
        "screen",
        screen(count, await pictureOf(heroShot.currentSrc || heroShot.src, cols, rows)),
      );
    } catch {
      // No poster, no mosaic: the hero's particles stay specks.
    }
  })();

  let moduleId = "latency";
  const keyOf = (look: ShapeName) => (look === "module" ? `module:${moduleId}` : look);
  const shapeOf = (look: ShapeName): Shape => {
    const s = shapes.get(keyOf(look)) ?? shapes.get("stars");
    if (!s) throw new Error("no shapes");
    return s;
  };

  const slots: Slot[] = [];
  for (const id of SECTIONS) {
    const section = document.getElementById(id);
    if (!section) continue;
    const look = LOOKS[id].shape;
    const el =
      look === "stars" ? section : (section.querySelector<HTMLElement>("[data-shape]") ?? section);
    const at = el.dataset["at"]?.split(/\s+/).map(Number);
    slots.push({
      id,
      look,
      section,
      el,
      cover: section.querySelector<HTMLElement>("[data-cover]"),
      at:
        at?.length === 3 && at.every(Number.isFinite)
          ? [at[0] ?? 0.5, at[1] ?? 0.5, at[2] ?? 1]
          : null,
      box: { x: 0, y: 0, w: 1, h: 1 },
      anchor: 0,
    });
  }

  const measure = () => {
    const y0 = scrollY;
    const max = Math.max(0, document.documentElement.scrollHeight - innerHeight);
    let last = 0;
    slots.forEach((slot, i) => {
      const r = slot.el.getBoundingClientRect();
      slot.box = { x: r.left, y: r.top + y0, w: r.width, h: r.height };
      const centre = slot.box.y + slot.box.h / 2 - innerHeight / 2;
      slot.anchor = i === 0 ? 0 : Math.max(last, Math.min(max, centre));
      last = slot.anchor;
    });
  };

  // Turning the logo by dragging it, with a little inertia.
  const drag = { on: false, x: 0, y: 0, yaw: 0, pitch: 0, vyaw: 0, vpitch: 0 };
  const saturnSlot = slots.find((s) => s.look === "saturn")?.el;
  if (saturnSlot) {
    saturnSlot.addEventListener("pointerdown", (ev) => {
      drag.on = true;
      drag.x = ev.clientX;
      drag.y = ev.clientY;
      saturnSlot.setPointerCapture(ev.pointerId);
    });
    saturnSlot.addEventListener("pointermove", (ev) => {
      if (!drag.on) return;
      const turn = dragTurn(ev.clientX - drag.x, ev.clientY - drag.y);
      drag.vyaw = turn.yaw;
      drag.vpitch = turn.pitch;
      drag.x = ev.clientX;
      drag.y = ev.clientY;
    });
    const up = () => {
      drag.on = false;
    };
    saturnSlot.addEventListener("pointerup", up);
    saturnSlot.addEventListener("pointercancel", up);
  }
  const axis = ringAxis();

  const rot = (look: ShapeName, time: number): Mat3 => {
    const t = reduced.matches ? 0 : time;
    switch (look) {
      case "saturn": {
        const turned = multiply(rotation([1, 0, 0], drag.pitch), rotation([0, 1, 0], drag.yaw));
        return multiply(turned, rotation(axis, t * 0.22));
      }
      case "module":
      case "check":
        return rotation([0, 1, 0], Math.sin(t * 0.55) * 0.42);
      case "monitor":
        return rotation([0, 1, 0], Math.sin(t * 0.25) * 0.14);
      default:
        return IDENTITY;
    }
  };

  const viewport = (): Placement => ({
    x: innerWidth / 2,
    y: innerHeight / 2,
    scale: Math.max(innerWidth, innerHeight),
    rot: IDENTITY,
    alpha: 1,
  });

  const placementOf = (slot: Slot, time: number): Placement => {
    if (slot.look === "stars") return viewport();
    const { x, y, w, h } = slot.box;
    const top = y - scrollY;
    const shape = shapeOf(slot.look);
    if (slot.at) {
      const [fx, fy, fs] = slot.at;
      return { x: x + fx * w, y: top + fy * h, scale: fs * w, rot: rot(slot.look, time), alpha: 1 };
    }
    const scale = Math.min(w / (2 * shape.half[0]), h / (2 * shape.half[1]));
    return { x: x + w / 2, y: top + h / 2, scale, rot: rot(slot.look, time), alpha: 1 };
  };

  let override: ((time: number) => Frame | null) | null = null;
  /** Something changed that the next frame must show, scroll or not. */
  let dirty = true;
  // A module picked while its section holds the screen morphs on its own clock.
  let swap: { from: Shape; start: number } | null = null;
  let clock = 0;
  let stopped = false;

  document.addEventListener("tabs:select", (ev) => {
    const id = (ev as CustomEvent<{ id: string }>).detail.id;
    if (id === moduleId || (!MODULE_ICONS[id] && id !== "error")) return;
    const before = shapeOf("module");
    moduleId = id;
    dirty = true;
    if (!reduced.matches) swap = { from: before, start: clock };
  });

  const coverOpacity = (i: number, at: number, t: number): number => {
    if (i === at) return Math.min(1, 1 - smooth(0, 0.3, t) + smooth(0.75, 1, t));
    if (i === at + 1) return smooth(0.72, 1, t);
    return i < at ? 1 : 0;
  };

  let lastSky = "";
  let lastSkyAt = 0;
  let lastY = -1;
  let lastMove = 0;
  let frameNo = 0;
  const opacities = new Map<HTMLElement, string>();
  const tick = (data: FrameData) => {
    if (stopped) return;
    clock = data.timestamp / 1000;
    const time = clock;
    if (override) {
      const f = override(time);
      if (f) {
        engine.draw(f, reduced.matches ? 0 : time);
        drawSky(slots[0]?.id, slots[0]?.id, 0, time);
        return;
      }
      override = null;
      dirty = true;
    }
    if (!drag.on) {
      drag.vyaw *= 0.94;
      drag.vpitch *= 0.94;
    }
    drag.yaw += drag.vyaw;
    drag.pitch = Math.max(-0.9, Math.min(0.9, drag.pitch + drag.vpitch));
    if (!drag.on) drag.pitch *= 0.985;

    const y = scrollY;
    if (y !== lastY) {
      lastY = y;
      lastMove = time;
    }
    // While the page scrolls, a morph runs or the logo is dragged, every
    // frame is drawn, so the shapes stay pinned to the page. At rest only
    // the slow idle motion is left, and half the frames are enough for it;
    // with reduced motion nothing moves at rest, so nothing is drawn.
    frameNo++;
    const busy =
      dirty ||
      time - lastMove < 0.3 ||
      swap !== null ||
      drag.on ||
      Math.abs(drag.vyaw) + Math.abs(drag.vpitch) > 1e-4;
    if (!busy && (reduced.matches || frameNo % 2 === 1)) return;
    dirty = false;

    let at = 0;
    while (at < slots.length - 1 && y >= (slots[at + 1]?.anchor ?? Infinity)) at++;
    const a = slots[at];
    const b = slots[Math.min(at + 1, slots.length - 1)];
    if (!a || !b) return;
    const span = b.anchor - a.anchor;
    const raw = a === b || span < 1 ? 0 : Math.min(1, Math.max(0, (y - a.anchor) / span));
    const t = reduced.matches ? (raw < 0.5 ? 0 : 1) : smooth(0.18, 0.82, raw);

    let frameNow: Frame;
    if (swap && a.look === "module" && t < 0.02) {
      const k = Math.min(1, (time - swap.start) / 0.9);
      const p = placementOf(a, time);
      frameNow = {
        from: swap.from,
        to: shapeOf("module"),
        fromAt: p,
        toAt: p,
        progress: k,
        swirl: 26,
      };
      if (k >= 1) swap = null;
    } else {
      swap = null;
      frameNow = {
        from: shapeOf(a.look),
        to: shapeOf(b.look),
        fromAt: placementOf(a, time),
        toAt: placementOf(b, time),
        progress: t,
        swirl: 80 * Math.min(1, innerWidth / 1440),
      };
    }
    engine.draw(frameNow, reduced.matches ? 0 : time);

    slots.forEach((slot, i) => {
      if (!slot.cover) return;
      const value = coverOpacity(i, at, t).toFixed(3);
      if (opacities.get(slot.cover) === value) return;
      opacities.set(slot.cover, value);
      slot.cover.style.opacity = value;
    });
    drawSky(a.id, b.id, t, time);
  };

  const drawSky = (
    from: SectionId | undefined,
    to: SectionId | undefined,
    t: number,
    time: number,
  ) => {
    if (!from || !to) return;
    const key = `${from}:${to}:${t.toFixed(3)}`;
    // The sky changes slowly: when the blend moves it is drawn up to 30 times
    // a second, otherwise about 7 times, for the drifting clouds and stars.
    const since = time - lastSkyAt;
    if (key === lastSky && (reduced.matches || since < 0.15)) return;
    if (key !== lastSky && since < 1 / 31) return;
    lastSky = key;
    lastSkyAt = time;
    const sa = skies.get(from);
    const sb = skies.get(to);
    if (!sa || !sb) return;
    const max = Math.max(1, document.documentElement.scrollHeight - innerHeight);
    nebula.draw(blendSky(sa, sb, t), reduced.matches ? 0 : time, (scrollY / max) * 1.4);
  };

  const onResize = () => {
    engine.resize();
    nebula.resize();
    const now = innerWidth / innerHeight;
    if (Math.abs(now - aspect) / aspect > 0.2) {
      aspect = now;
      dim();
    }
    measure();
    lastSky = "";
    dirty = true;
  };
  addEventListener("resize", onResize);
  new ResizeObserver(() => {
    measure();
    dirty = true;
  }).observe(document.body);
  void document.fonts.ready.then(measure);
  measure();

  frame.render(tick, true);

  engine.onFail = () => {
    stopped = true;
    cancelFrame(tick);
    nebula.destroy();
    stillPage();
  };

  const bySection = (id: SectionId) => slots.find((s) => s.id === id);
  return {
    takeOver(fn) {
      override = fn;
    },
    placement(id, time) {
      const slot = bySection(id);
      return slot ? placementOf(slot, time) : viewport();
    },
    shape(id) {
      return shapeOf(LOOKS[id].shape);
    },
    scatter(bright) {
      return stars(count, innerWidth / innerHeight, palette, bright, 53);
    },
    viewport,
    get saturn() {
      return shapeOf("saturn");
    },
    ready,
    covers: slots.flatMap((s) => (s.cover ? [s.cover] : [])),
    palette,
  };
}
