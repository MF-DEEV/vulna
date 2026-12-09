import { For } from "solid-js";

const TICKS = 40;

/**
 * A ring of ticks lit up to `value` percent, with the value in the middle.
 * Fewer than half lit turns it red-orange, and the number says the same.
 */
export function RadialGauge(props: { value: number; label: string; size?: number }) {
  const size = () => props.size ?? 52;
  const lit = () => Math.round((Math.min(100, Math.max(0, props.value)) / 100) * TICKS);
  const tone = () => (props.value >= 90 ? "on" : props.value >= 50 ? "mid" : "fail");
  const ticks = Array.from({ length: TICKS }, (_, i) => {
    const angle = (i / TICKS) * Math.PI * 2 - Math.PI / 2;
    const long = i % 5 === 0;
    const r1 = long ? 15.5 : 17;
    const r2 = 21.5;
    return {
      i,
      x1: 26 + Math.cos(angle) * r1,
      y1: 26 + Math.sin(angle) * r1,
      x2: 26 + Math.cos(angle) * r2,
      y2: 26 + Math.sin(angle) * r2,
    };
  });
  return (
    <span class="gauge" data-tone={tone()} role="img" aria-label={props.label}>
      <svg viewBox="0 0 52 52" width={size()} height={size()} aria-hidden="true">
        <For each={ticks}>
          {(t) => (
            <line
              x1={t.x1}
              y1={t.y1}
              x2={t.x2}
              y2={t.y2}
              classList={{ lit: t.i < lit() }}
              style={{ "--i": String(t.i) }}
            />
          )}
        </For>
      </svg>
      <span class="gauge-v" aria-hidden="true">
        {Math.round(props.value)}
        <small>%</small>
      </span>
    </span>
  );
}
