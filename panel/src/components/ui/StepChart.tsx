import { createMemo, createSignal, For, Show } from "solid-js";

const W = 360;
const H = 150;
const PAD_TOP = 30;
const PAD_BOTTOM = 8;

/**
 * A stepped line over a dot grid, one step per bucket, with one bucket
 * highlighted: its value in a lime tag and its label in lime under the axis.
 * The busiest bucket is highlighted until the pointer or the arrow keys pick
 * another; the chart is a slider for the keyboard and for screen readers.
 */
export function StepChart(props: {
  values: readonly number[];
  /** The label under bucket `i`, e.g. `-35s`. */
  labelOf: (i: number) => string;
  /** What bucket `i` holds, read out as the slider's value. */
  describe: (i: number) => string;
  format: (v: number) => string;
  name: string;
}) {
  const [picked, setPicked] = createSignal<number | null>(null);
  const n = () => Math.max(1, props.values.length);
  const peakIndex = createMemo(() => {
    let best = 0;
    props.values.forEach((v, i) => {
      if (v >= (props.values[best] ?? 0)) best = i;
    });
    return best;
  });
  const active = () => Math.min(n() - 1, picked() ?? peakIndex());
  const top = createMemo(() => Math.max(1, ...props.values) * 1.12);
  const x = (i: number) => (i / n()) * W;
  const y = (v: number) => PAD_TOP + (1 - v / top()) * (H - PAD_TOP - PAD_BOTTOM);
  const path = createMemo(() => {
    const vs = props.values;
    if (vs.length === 0) return "";
    let d = `M0 ${y(vs[0] ?? 0).toFixed(1)}`;
    vs.forEach((v, i) => {
      const yy = y(v).toFixed(1);
      if (i > 0) d += ` V${yy}`;
      d += ` H${x(i + 1).toFixed(1)}`;
    });
    return d;
  });
  const cx = () => x(active()) + W / n() / 2;
  const cy = () => y(props.values[active()] ?? 0);
  const labels = createMemo(() => {
    const out = new Set<number>([0, Math.round((n() - 1) / 3), Math.round((2 * (n() - 1)) / 3)]);
    out.add(n() - 1);
    out.add(active());
    // A label right next to the highlighted one would collide with it.
    for (const i of [...out]) if (i !== active() && Math.abs(i - active()) === 1) out.delete(i);
    return [...out].sort((a, b) => a - b);
  });

  const pickAt = (ev: PointerEvent) => {
    const svg = ev.currentTarget as SVGSVGElement;
    const rect = svg.getBoundingClientRect();
    const i = Math.floor(((ev.clientX - rect.left) / rect.width) * n());
    setPicked(Math.min(n() - 1, Math.max(0, i)));
  };
  const onKey = (ev: KeyboardEvent) => {
    const keys: Record<string, number> = {
      ArrowLeft: active() - 1,
      ArrowDown: active() - 1,
      ArrowRight: active() + 1,
      ArrowUp: active() + 1,
      Home: 0,
      End: n() - 1,
    };
    const next = keys[ev.key];
    if (next === undefined) return;
    ev.preventDefault();
    setPicked(Math.min(n() - 1, Math.max(0, next)));
  };

  return (
    <div
      class="steps"
      role="slider"
      tabIndex={0}
      aria-label={props.name}
      aria-valuemin={0}
      aria-valuemax={n() - 1}
      aria-valuenow={active()}
      aria-valuetext={props.describe(active())}
      onKeyDown={onKey}
    >
      <div class="steps-plot">
        <svg
          viewBox={`0 0 ${String(W)} ${String(H)}`}
          preserveAspectRatio="none"
          aria-hidden="true"
          onPointerMove={pickAt}
          onPointerDown={pickAt}
          onPointerLeave={() => setPicked(null)}
        >
          <path class="steps-line" d={path()} vector-effect="non-scaling-stroke" />
          <line
            class="steps-drop"
            x1={cx()}
            x2={cx()}
            y1={cy()}
            y2={H}
            vector-effect="non-scaling-stroke"
          />
        </svg>
        <span
          class="steps-point"
          style={{ left: `${String((cx() / W) * 100)}%`, top: `${String((cy() / H) * 100)}%` }}
          aria-hidden="true"
        />
        <span
          class="steps-tag"
          classList={{ flip: cx() / W > 0.75 }}
          style={{ left: `${String((cx() / W) * 100)}%`, top: `${String((cy() / H) * 100)}%` }}
          aria-hidden="true"
        >
          {props.format(props.values[active()] ?? 0)}
        </span>
      </div>
      <div class="steps-axis" aria-hidden="true">
        <For each={labels()}>
          {(i) => (
            <span
              classList={{ on: i === active() }}
              style={{ left: `${String(((x(i) + W / n() / 2) / W) * 100)}%` }}
            >
              {props.labelOf(i)}
            </span>
          )}
        </For>
      </div>
      <Show when={props.values.every((v) => v === 0)}>
        <p class="steps-empty">No requests in the last minute.</p>
      </Show>
    </div>
  );
}
