import { createEffect, createMemo, on, onCleanup, onMount } from "solid-js";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import type { RequestEvent } from "../bindings/RequestEvent";
import { chaosLabel, formatMs, isBroken } from "../lib/events";

const WINDOW_S = 60;
const Y_MIN = 10;
const Y_MAX = 10_000;
/** How close the pointer has to be to a stick to pick it, in CSS pixels. */
const PICK_PX = 8;

interface Props {
  events: readonly RequestEvent[];
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent, by: "pointer") => void;
  reducedMotion: boolean;
  /** False while disconnected: the time axis then stops at the last update. */
  live: boolean;
}

function token(name: string, fallback: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return value || fallback;
}

function hatchPattern(ctx: CanvasRenderingContext2D, color: string): CanvasPattern | null {
  const size = Math.round(6 * uPlot.pxRatio);
  const tile = document.createElement("canvas");
  tile.width = tile.height = size;
  const t = tile.getContext("2d");
  if (!t) return null;
  t.strokeStyle = color;
  t.lineWidth = uPlot.pxRatio;
  t.beginPath();
  t.moveTo(0, size);
  t.lineTo(size, 0);
  t.stroke();
  return ctx.createPattern(tile, "repeat");
}

/**
 * The 60 s "seismograph": one stick per request, height is total time on a log
 * scale. Requests a module touched are wider, hatched and capped; injected
 * errors reach the top. The log below is the accessible view of the same data.
 */
export function Scope(props: Props) {
  let host!: HTMLDivElement;
  let tip!: HTMLDivElement;
  let plot: uPlot | undefined;
  let points: RequestEvent[] = [];

  const visible = createMemo(() => {
    const cutoff = Date.now() - (WINDOW_S + 2) * 1000;
    return props.events
      .filter((e) => e.started_at_ms >= cutoff)
      .sort((a, b) => a.started_at_ms - b.started_at_ms);
  });

  // While disconnected, time stands still on the chart, like on the readouts.
  let frozenAt: number | null = null;
  const nowS = () => {
    if (props.live) frozenAt = null;
    else frozenAt ??= Date.now();
    return (frozenAt ?? Date.now()) / 1000;
  };

  onMount(() => {
    const fg = token("--fg", "#ededed");
    const muted = token("--muted", "#8f8f8f");
    const passed = token("--chart-pass", "#6b6b6b");
    const grid = token("--line", "#222");
    const font = `11px ${token("--f-mono", "monospace")}`;
    let hatch: CanvasPattern | null = null;

    const draw = (u: uPlot) => {
      const { ctx } = u;
      const { left, top, width, height } = u.bbox;
      const base = top + height;
      const px = uPlot.pxRatio;
      hatch ??= hatchPattern(ctx, fg);
      ctx.save();
      ctx.beginPath();
      ctx.rect(left, top, width, height);
      ctx.clip();
      for (const e of points) {
        const x = Math.round(u.valToPos(e.started_at_ms / 1000, "x", true));
        if (x < left - 4 * px || x > left + width + 4 * px) continue;
        const injectedError = e.applied.some((a) => a.module === "error");
        const y = injectedError
          ? top
          : u.valToPos(Math.min(Y_MAX, Math.max(Y_MIN, e.total_ms)), "y", true);
        const h = Math.max(base - y, 2 * px);
        if (!isBroken(e)) {
          ctx.fillStyle = passed;
          ctx.fillRect(x, base - h, Math.max(1, Math.round(px)), h);
          continue;
        }
        const w = 5 * px;
        ctx.fillStyle = hatch ?? fg;
        ctx.fillRect(x - 2 * px, base - h, w, h);
        ctx.fillStyle = fg;
        ctx.fillRect(x - 2 * px, base - h, w, 2 * px);
      }
      const sel = props.selected;
      if (sel) {
        const x = Math.round(u.valToPos(sel.started_at_ms / 1000, "x", true)) + 0.5;
        ctx.strokeStyle = fg;
        ctx.lineWidth = px;
        ctx.setLineDash([3 * px, 3 * px]);
        ctx.beginPath();
        ctx.moveTo(x, top);
        ctx.lineTo(x, base);
        ctx.stroke();
      }
      ctx.restore();
    };

    // Pick by pixel distance from the current data rather than `cursor.idx`,
    // which can point into the previous data set and snaps to any distance.
    const nearest = (u: uPlot): RequestEvent | undefined => {
      const left = u.cursor.left;
      if (left == null || left < 0) return undefined;
      let best: RequestEvent | undefined;
      let bestDistance = PICK_PX;
      for (const e of points) {
        const distance = Math.abs(u.valToPos(e.started_at_ms / 1000, "x") - left);
        if (distance < bestDistance) {
          best = e;
          bestDistance = distance;
        }
      }
      return best;
    };

    const showTip = (u: uPlot) => {
      const e = nearest(u);
      const left = u.cursor.left ?? -1;
      if (!e) {
        tip.classList.remove("on");
        return;
      }
      tip.textContent = `${e.method} ${e.path}  ${formatMs(e.total_ms)}  ${chaosLabel(e)}`;
      const maxLeft = host.clientWidth - tip.offsetWidth - 8;
      tip.style.left = `${String(Math.max(8, Math.min(left + 12, maxLeft)))}px`;
      tip.style.top = `${String(Math.max(8, (u.cursor.top ?? 0) - 36))}px`;
      tip.classList.add("on");
    };

    const opts: uPlot.Options = {
      width: host.clientWidth,
      height: host.clientHeight,
      legend: { show: false },
      cursor: {
        x: false,
        y: false,
        points: { show: false },
        drag: { x: false, y: false },
      },
      scales: {
        x: { time: false, auto: false, range: () => [nowS() - WINDOW_S, nowS()] },
        // 3 is uPlot.Scale.Distr.Logarithmic, a const enum that isolated modules cannot read.
        // eslint-disable-next-line @typescript-eslint/no-unsafe-enum-assignment
        y: { distr: 3, log: 10, auto: false, range: [Y_MIN, Y_MAX] },
      },
      axes: [
        {
          size: 28,
          stroke: muted,
          font,
          grid: { stroke: grid, width: 1 },
          ticks: { show: false },
          splits: () => {
            const now = nowS();
            return [50, 40, 30, 20, 10].map((s) => now - s);
          },
          values: (_u, splits) => splits.map((s) => `-${String(Math.round(nowS() - s))}s`),
        },
        {
          stroke: muted,
          font,
          size: 48,
          grid: { stroke: grid, width: 1, dash: [2, 4] },
          ticks: { show: false },
          splits: () => [10, 100, 1000, 10_000],
          // uPlot hands in null for ticks it drops when the plot is short.
          values: (_u, splits) =>
            (splits as (number | null)[]).map((v) =>
              v === null ? "" : v >= 1000 ? `${String(v / 1000)}s` : `${String(v)}ms`,
            ),
        },
      ],
      series: [{}, { paths: () => null, points: { show: false } }],
      hooks: { draw: [draw], setCursor: [showTip] },
    };

    plot = new uPlot(opts, [[], []], host);
    const u = plot;
    const select = () => {
      const e = nearest(u);
      if (e) props.onSelect(e, "pointer");
    };
    u.over.addEventListener("click", select);
    u.over.addEventListener("mouseleave", () => {
      tip.classList.remove("on");
    });

    const resize = new ResizeObserver(() => {
      u.setSize({ width: host.clientWidth, height: host.clientHeight });
    });
    resize.observe(host);

    let frame = 0;
    let interval: ReturnType<typeof setInterval> | undefined;
    const tick = () => {
      // Hidden (another tab is showing): nothing to draw.
      if (props.live && host.clientWidth > 0) {
        u.setScale("x", { min: nowS() - WINDOW_S, max: nowS() });
      }
    };
    if (props.reducedMotion) {
      interval = setInterval(tick, 1000);
    } else {
      const loop = () => {
        tick();
        frame = requestAnimationFrame(loop);
      };
      frame = requestAnimationFrame(loop);
    }

    onCleanup(() => {
      cancelAnimationFrame(frame);
      clearInterval(interval);
      resize.disconnect();
      u.destroy();
    });
  });

  // Move the selection marker even when no traffic arrives.
  createEffect(
    on(
      () => props.selected,
      () => plot?.redraw(false, false),
      { defer: true },
    ),
  );

  createEffect(() => {
    points = visible();
    plot?.setData(
      [points.map((e) => e.started_at_ms / 1000), points.map((e) => Math.max(Y_MIN, e.total_ms))],
      false,
    );
  });

  return (
    <div
      class="scope"
      role="img"
      aria-label="Requests over the last 60 seconds. Each line is one request; taller means slower. Requests a module touched are wide and hatched."
    >
      <div class="scope-plot" ref={host} />
      <div class="tip" ref={tip} aria-hidden="true" />
    </div>
  );
}
