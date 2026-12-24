import { createEffect, onCleanup, onMount, untrack } from "solid-js";
import type { EventFeed } from "../../lib/feed";
import { isBroken } from "../../lib/events";
import { reducedMotion } from "../../lib/motion";
import { token } from "../../lib/tokens";
import { createVisible } from "../../lib/visible";

const BUCKETS = 44;
const BUCKET_MS = 150;

/**
 * A small waveform of the traffic of the last few seconds: one bar per 150 ms,
 * as tall as the requests that finished in it, red-orange where a module broke
 * some. It scrolls while connected and stands still otherwise. Decorative: the
 * readouts next to it carry the numbers.
 */
export function LiveWave(props: { feed: EventFeed; live: boolean }) {
  let canvas!: HTMLCanvasElement;
  const total = new Float32Array(BUCKETS);
  const broken = new Float32Array(BUCKETS);
  const visible = createVisible(() => canvas);
  /** `props.live`, for the feed's callback. */
  let moving = untrack(() => props.live);
  createEffect(() => {
    moving = props.live;
  });

  const shift = () => {
    total.copyWithin(0, 1);
    broken.copyWithin(0, 1);
    total[BUCKETS - 1] = 0;
    broken[BUCKETS - 1] = 0;
  };

  const draw = () => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (w === 0) return;
    if (canvas.width !== Math.round(w * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    let peak = 1;
    for (const v of total) peak = Math.max(peak, v);
    const step = w / BUCKETS;
    const pass = token("--accent", "#72e6ee");
    const bad = token("--danger", "#ff6d58");
    for (let i = 0; i < BUCKETS; i++) {
      const v = total[i] ?? 0;
      const amp = Math.max(1, (v / peak) * (h / 2 - 1));
      const x = Math.round(i * step);
      ctx.globalAlpha = props.live ? 0.25 + (0.75 * i) / BUCKETS : 0.25;
      ctx.fillStyle = (broken[i] ?? 0) > 0 ? bad : pass;
      ctx.fillRect(x, h / 2 - amp, Math.max(1, step - 1.5), amp * 2);
    }
    ctx.globalAlpha = 1;
  };

  onMount(() => {
    const off = props.feed.subscribe(({ events, initial, late }) => {
      // While hidden or standing still the wave doesn't move, so traffic from
      // then would pile into one bar. Late fires are on requests counted before.
      if (initial || late || !visible() || !moving) return;
      total[BUCKETS - 1] = (total[BUCKETS - 1] ?? 0) + events.length;
      broken[BUCKETS - 1] = (broken[BUCKETS - 1] ?? 0) + events.filter(isBroken).length;
    });
    let timer: ReturnType<typeof setInterval> | undefined;
    createEffect(() => {
      clearInterval(timer);
      timer = undefined;
      if (!visible()) return;
      draw();
      // With motion off the wave holds still.
      if (reducedMotion()) return;
      timer = setInterval(() => {
        if (props.live) shift();
        draw();
      }, BUCKET_MS);
    });
    onCleanup(() => {
      off();
      clearInterval(timer);
    });
  });

  return <canvas ref={canvas} class="wave" aria-hidden="true" />;
}
