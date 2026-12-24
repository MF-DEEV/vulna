import { createEffect, createMemo, on, onCleanup, onMount } from "solid-js";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import type { RequestEvent } from "../bindings/RequestEvent";
import { columns } from "../lib/columns";
import { chaosLabel, formatMs, isBroken, statusText } from "../lib/events";
import { token } from "../lib/tokens";

const WINDOW_S = 60;
const Y_MIN = 10;
const Y_MAX = 10_000;
/** How close the pointer has to be to a stick to pick it, in CSS pixels. */
const PICK_PX = 8;
/** Width of a broken request's stick, in CSS pixels. */
const STICK_PX = 4;
/** Busy traffic: one column per this many CSS pixels, a pixel of it a gap. */
const COLUMN_PX = 5;

/** How tall a request is drawn, in ms: injected errors reach the top. */
const heightMs = (e: RequestEvent) =>
  e.applied.some((a) => a.module === "error")
    ? Y_MAX
    : Math.min(Y_MAX, Math.max(Y_MIN, e.total_ms));

interface Props {
  events: readonly RequestEvent[];
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent, by: "pointer") => void;
  reducedMotion: boolean;
  /** False while disconnected: the time axis then stops at the last update. */
  live: boolean;
  /** Moments a scenario's blocks changed, with what came on, drawn as labelled lines. */
  marks: readonly { atMs: number; label: string }[];
}

/** Longest mark label drawn on the chart, in characters. */
const MARK_CHARS = 28;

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
 * errors reach the top. With more requests than pixels, each column stands for
 * several: as tall as the slowest one, stronger with more of them. The log
 * below is the accessible view of the same data.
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
    const fg = token("--fg", "#e6e7ec");
    const muted = token("--muted", "#9093a0");
    const mark = token("--chart-mark", "#7c7f8b");
    const passed = token("--chart-pass", "#3f8c98");
    const broken = token("--chart-broken", "#ff6d58");
    const pick = token("--chart-pick", "#e6f86a");
    const pickInk = token("--lime-ink", "#1c2105");
    const grid = token("--chart-grid", "#202128");
    const bg = token("--panel", "#15161b");
    const mono = token("--f-mono", "monospace");
    const font = `11px ${token("--f-mono", "monospace")}`;
    let hatch: CanvasPattern | null = null;

    const draw = (u: uPlot) => {
      const { ctx } = u;
      const { left, top, width, height } = u.bbox;
      const base = top + height;
      const px = uPlot.pxRatio;
      hatch ??= hatchPattern(ctx, broken);
      ctx.save();
      ctx.beginPath();
      ctx.rect(left, top, width, height);
      ctx.clip();
      // The canvas is in device pixels; uPlot scales its own axis text.
      ctx.font = `${String(Math.round(11 * px))}px ${mono}`;
      ctx.textBaseline = "top";
      // uPlot leaves its axis labels' alignment on the context.
      ctx.textAlign = "left";
      // Marks go under the sticks, so labels never hide a request.
      // Newest first, so the latest change always gets its label. Labels go
      // on up to four rows; one that fits nowhere leaves just its line.
      const rows: [number, number][][] = [[], [], [], []];
      for (const m of [...props.marks].reverse()) {
        const x = Math.round(u.valToPos(m.atMs / 1000, "x", true)) + 0.5;
        if (x < left || x > left + width) continue;
        ctx.strokeStyle = mark;
        ctx.lineWidth = px;
        ctx.setLineDash([6 * px, 3 * px]);
        ctx.beginPath();
        ctx.moveTo(x, top);
        ctx.lineTo(x, base);
        ctx.stroke();
        ctx.setLineDash([]);
        const text = m.label.length > MARK_CHARS ? `${m.label.slice(0, MARK_CHARS - 1)}…` : m.label;
        const w = ctx.measureText(text).width + 6 * px;
        // Labels near the right edge go to the left of their line.
        const tx = Math.max(left, x + w + 2 * px > left + width ? x - w - 2 * px : x + 2 * px);
        const row = rows.findIndex((taken) =>
          taken.every(([from, to]) => tx + w + 4 * px < from || tx > to + 4 * px),
        );
        if (row < 0) continue;
        rows[row]?.push([tx, tx + w]);
        const ty = top + (2 + row * 17) * px;
        ctx.fillStyle = bg;
        ctx.fillRect(tx, ty, w, 15 * px);
        ctx.fillStyle = fg;
        ctx.fillText(text, tx + 3 * px, ty + 2 * px);
      }
      // Broken requests: a faint hatched body and a solid cap. The bodies are
      // filled as one shape, so a run of them reads as a shaded band under a
      // skyline of caps instead of a solid wall; the hatch, the width and the
      // cap tell them from passed ones without colour. The caps go on last so
      // a slower passed request next to one can't hide it.
      const w = STICK_PX * px;
      const stick = (ms: number) => Math.max(base - u.valToPos(ms, "y", true), 2 * px);
      const drawColumns = () => {
        const sliceMs = (WINDOW_S * 1000 * COLUMN_PX * px) / width;
        const all = columns(points, sliceMs, heightMs);
        const most = all.reduce((max, c) => Math.max(max, c.passed), 1);
        for (const c of all) {
          const x = Math.round(u.valToPos(c.atMs / 1000, "x", true)) - 2 * px;
          if (x < left - w || x > left + width) continue;
          // The hatch goes behind, stronger with the share that broke, and the
          // cap on top, so a slow passed request can't hide it.
          if (c.broken > 0) {
            const h = stick(c.brokenMs);
            ctx.globalAlpha = 0.15 + 0.5 * (c.broken / (c.passed + c.broken));
            ctx.fillStyle = hatch ?? broken;
            ctx.fillRect(x, base - h, w, h);
          }
          if (c.passed > 0) {
            const h = stick(c.passedMs);
            ctx.globalAlpha = 0.35 + 0.65 * (c.passed / most);
            ctx.fillStyle = passed;
            ctx.fillRect(x, base - h, w, h);
          }
          if (c.broken > 0) {
            ctx.globalAlpha = 1;
            ctx.fillStyle = broken;
            ctx.fillRect(x, base - stick(c.brokenMs), w, 2 * px);
          }
        }
        ctx.globalAlpha = 1;
      };
      const caps: [number, number][] = [];
      const passes: [number, number][] = [];
      const dense = points.length > width / px;
      if (dense) drawColumns();
      ctx.beginPath();
      for (const e of dense ? [] : points) {
        const x = Math.round(u.valToPos(e.started_at_ms / 1000, "x", true));
        if (x < left - 4 * px || x > left + width + 4 * px) continue;
        const h = stick(heightMs(e));
        if (!isBroken(e)) {
          passes.push([x, h]);
          continue;
        }
        ctx.rect(x - 2 * px, base - h, w, h);
        caps.push([x, h]);
      }
      ctx.globalAlpha = 0.28;
      ctx.fillStyle = hatch ?? broken;
      ctx.fill();
      ctx.globalAlpha = 1;
      ctx.fillStyle = passed;
      for (const [x, h] of passes) ctx.fillRect(x, base - h, Math.max(1, Math.round(px)), h);
      ctx.fillStyle = broken;
      for (const [x, h] of caps) ctx.fillRect(x - 2 * px, base - h, w, 2 * px);
      // The picked request: a dashed lime line, a point on its stick and a tag,
      // like the highlighted point on the Throughput chart.
      const sel = props.selected;
      if (sel) {
        const x = Math.round(u.valToPos(sel.started_at_ms / 1000, "x", true)) + 0.5;
        const y = u.valToPos(heightMs(sel), "y", true);
        ctx.strokeStyle = pick;
        ctx.lineWidth = px;
        ctx.setLineDash([3 * px, 3 * px]);
        ctx.beginPath();
        ctx.moveTo(x, top);
        ctx.lineTo(x, base);
        ctx.stroke();
        ctx.setLineDash([]);
        if (x >= left && x <= left + width) {
          const size = 7 * px;
          ctx.fillStyle = pick;
          ctx.fillRect(x - size / 2, y - size / 2, size, size);
          const text = `${statusText(sel)}  ${formatMs(sel.total_ms)}`;
          const tw = ctx.measureText(text).width + 10 * px;
          const tx = Math.min(left + width - tw, Math.max(left, x + 8 * px));
          const ty = Math.max(top + 2 * px, Math.min(base - 18 * px, y - 8 * px));
          ctx.fillStyle = pick;
          ctx.fillRect(tx, ty, tw, 16 * px);
          ctx.fillStyle = pickInk;
          ctx.fillText(text, tx + 5 * px, ty + 2.5 * px);
        }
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
    let lastTick = 0;
    const tick = () => {
      // Hidden (another tab is showing): nothing to draw.
      if (props.live && host.clientWidth > 0) {
        u.setScale("x", { min: nowS() - WINDOW_S, max: nowS() });
      }
    };
    // Scrolls with every frame, or steps once a second with motion off (read
    // each frame, since motion can be paused from the palette).
    const loop = (t: number) => {
      if (!props.reducedMotion || t - lastTick >= 1000) {
        lastTick = t;
        tick();
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);

    onCleanup(() => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      u.destroy();
    });
  });

  // Move the selection marker, and draw new marks, even when no traffic arrives.
  createEffect(
    on(
      () => [props.selected, props.marks],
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
      aria-label="Requests over the last 60 seconds. Each line is one request; taller means slower. In busy traffic each column stands for several. Requests a module touched are wide and hatched. Dashed lines mark when a scenario's blocks changed."
    >
      <div class="scope-plot" ref={host} aria-hidden="true" />
      <div class="tip" ref={tip} aria-hidden="true" />
    </div>
  );
}
