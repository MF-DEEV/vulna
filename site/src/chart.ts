import { blockAt, formatMs, statsAt, stickHeight, summarize } from "./replay.ts";
import { type Session, outcome } from "./session.ts";

const SPEED = 3;
const HOLD_MS = 2500;
const WINDOW_MS = 3000;

interface Palette {
  ink: string;
  ink3: string;
  line: string;
  broken: string;
  font: string;
  untouched: number;
  block: number;
}

/** The chart's colours and sizes, from the tokens in tokens.css. */
function palette(el: Element): Palette {
  const css = getComputedStyle(el);
  const get = (name: string) => css.getPropertyValue(name).trim();
  return {
    ink: get("--ink"),
    ink3: get("--ink-3"),
    line: get("--line"),
    broken: get("--broken"),
    font: `${get("--chart-text")} ${get("--font-mono")}`,
    untouched: Number(get("--chart-untouched")) || 0.6,
    block: Number(get("--chart-block")) || 0.5,
  };
}

export interface ChartElements {
  canvas: HTMLCanvasElement;
  toggle: HTMLButtonElement;
  rate: HTMLElement;
  broken: HTMLElement;
  p95: HTMLElement;
  phase: HTMLElement;
  announcer: HTMLElement;
}

/** Replays a recorded session on a canvas, a few times faster than it happened. */
export function mountChart(session: Session, el: ChartElements): void {
  const ctx = el.canvas.getContext("2d");
  if (!ctx) return;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  let width = 0;
  let height = 0;
  let playing = !reduced.matches;
  let visible = true;
  let at = reduced.matches ? session.lengthMs : 0;
  let held = 0;
  let last: number | null = null;
  let frame = 0;
  let colors = palette(el.canvas);
  let loops = 0;
  let asked = false;
  let announced: string | null = null;

  const resize = () => {
    const box = el.canvas.getBoundingClientRect();
    const ratio = Math.min(2, window.devicePixelRatio || 1);
    width = box.width;
    height = box.height;
    el.canvas.width = Math.round(width * ratio);
    el.canvas.height = Math.round(height * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    draw();
  };

  const draw = () => {
    const top = 26;
    const bottom = 26;
    const left = 46;
    const right = 8;
    const resetZone = 12;
    const baseline = height - bottom - resetZone;
    const plot = baseline - top;
    const span = width - left - right;
    const x = (t: number) => left + (t / session.lengthMs) * span;

    ctx.clearRect(0, 0, width, height);
    ctx.font = colors.font;
    ctx.textBaseline = "middle";

    for (const block of session.blocks) {
      if (block.start > at) continue;
      const x0 = x(block.start);
      const x1 = x(Math.min(block.end, at));
      ctx.fillStyle = colors.line;
      ctx.globalAlpha = colors.block;
      ctx.fillRect(x0, top, x1 - x0, plot);
      ctx.globalAlpha = 1;
      ctx.fillStyle = colors.ink;
      ctx.fillRect(x0, 4, x1 - x0, 3);
      ctx.fillRect(Math.round(x0), 4, 1, top + plot - 4);
      ctx.fillText(block.name, x0 + 5, 16);
    }

    ctx.strokeStyle = colors.line;
    ctx.fillStyle = colors.ink3;
    ctx.lineWidth = 1;
    for (const [ms, text] of [
      [1, "1ms"],
      [10, "10ms"],
      [100, "100ms"],
      [1000, "1s"],
      [10_000, "10s"],
    ] as const) {
      const y = Math.round(baseline - stickHeight(ms, plot)) + 0.5;
      ctx.beginPath();
      ctx.moveTo(left, y);
      ctx.lineTo(width - right, y);
      ctx.stroke();
      ctx.fillText(text, 0, y);
    }
    for (let s = 0; s <= session.lengthMs / 1000; s += 10) {
      const label = `${String(s)}s`;
      const lx = Math.min(x(s * 1000), width - right - ctx.measureText(label).width);
      ctx.fillText(label, lx, height - 10);
    }

    for (const e of session.events) {
      if (e.t > at) break;
      const ex = Math.round(x(e.t)) + 0.5;
      const kind = outcome(e);
      if (e.reset) {
        ctx.globalAlpha = 1;
        ctx.strokeStyle = colors.broken;
        ctx.beginPath();
        ctx.moveTo(ex, baseline + 3);
        ctx.lineTo(ex, baseline + resetZone);
        ctx.stroke();
        continue;
      }
      const top = baseline - stickHeight(e.ms, plot);
      ctx.strokeStyle = kind === "broken" ? colors.broken : colors.ink;
      ctx.globalAlpha = kind === "ok" ? colors.untouched : 1;
      ctx.beginPath();
      ctx.moveTo(ex, baseline);
      ctx.lineTo(ex, top);
      ctx.stroke();
      if (kind === "broken") {
        // A cap, so a broken request differs by shape as well as colour.
        ctx.fillStyle = colors.broken;
        ctx.fillRect(ex - 2.5, top - 2, 5, 3);
      }
    }
    ctx.globalAlpha = 1;

    ctx.strokeStyle = colors.ink;
    ctx.beginPath();
    ctx.moveTo(left, baseline + 0.5);
    ctx.lineTo(width - right, baseline + 0.5);
    ctx.stroke();

    if (at < session.lengthMs) {
      const px = Math.round(x(at)) + 0.5;
      ctx.beginPath();
      ctx.moveTo(px, top - 4);
      ctx.lineTo(px, baseline + resetZone);
      ctx.stroke();
    }
  };

  const readouts = () => {
    const stats =
      at >= session.lengthMs
        ? summarize(session.events, session.lengthMs)
        : statsAt(session.events, at, WINDOW_MS);
    el.rate.textContent = stats.rate.toFixed(0);
    el.broken.textContent = `${String(Math.round(stats.broken * 100))}%`;
    el.p95.textContent = formatMs(stats.p95);
    const block = at >= session.lengthMs ? null : blockAt(session, at);
    const phase = at >= session.lengthMs ? "whole run" : (block?.name ?? "good signal");
    el.phase.textContent = phase;
    // Announce the phases only on a replay someone started, and only once.
    if (playing && asked && loops === 0 && phase !== announced) {
      announced = phase;
      el.announcer.textContent =
        block === null ? "" : `${block.name} at ${String(Math.round(block.start / 1000))} seconds`;
    }
  };

  let lastReadout = 0;
  const tick = (now: number) => {
    frame = 0;
    if (!playing || !visible) {
      last = null;
      return;
    }
    // Capped, so a frame after a stall doesn't jump the replay ahead.
    const dt = last === null ? 0 : Math.min(100, now - last);
    last = now;
    if (at >= session.lengthMs) {
      held += dt;
      if (held >= HOLD_MS) {
        at = 0;
        held = 0;
        loops += 1;
      }
    } else {
      at = Math.min(session.lengthMs, at + dt * SPEED);
    }
    draw();
    if (now - lastReadout > 200) {
      lastReadout = now;
      readouts();
    }
    frame = requestAnimationFrame(tick);
  };

  const run = () => {
    if (frame === 0 && playing && visible) frame = requestAnimationFrame(tick);
  };

  const setPlaying = (value: boolean) => {
    playing = value;
    last = null;
    el.toggle.textContent = value ? "Pause" : "Play";
    if (value) {
      if (at >= session.lengthMs) {
        at = 0;
        held = 0;
      }
      run();
    } else {
      cancelAnimationFrame(frame);
      frame = 0;
      readouts();
    }
  };

  el.toggle.addEventListener("click", () => {
    asked = true;
    loops = 0;
    announced = null;
    setPlaying(!playing);
  });
  new ResizeObserver(resize).observe(el.canvas);
  let onScreen = true;
  const sync = () => {
    visible = onScreen && document.visibilityState === "visible";
    last = null;
    run();
  };
  new IntersectionObserver(([entry]) => {
    onScreen = entry?.isIntersecting ?? true;
    sync();
  }).observe(el.canvas);
  document.addEventListener("visibilitychange", sync);
  void document.fonts.ready.then(() => {
    draw();
  });
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    colors = palette(el.canvas);
    draw();
  });
  reduced.addEventListener("change", () => {
    if (reduced.matches) {
      at = session.lengthMs;
      setPlaying(false);
      draw();
    }
  });

  setPlaying(playing);
  resize();
  readouts();
}
