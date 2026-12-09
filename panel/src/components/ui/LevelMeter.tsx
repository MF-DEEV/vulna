import { For } from "solid-js";

/**
 * A stack of thin bars beside a big number, lit from the bottom up to `value`
 * (0..1). Decorative: the number next to it carries the value.
 */
export function LevelMeter(props: { value: number; bars?: number; tone?: "on" | "idle" | "fail" }) {
  const count = () => props.bars ?? 10;
  const lit = () => Math.round(Math.min(1, Math.max(0, props.value)) * count());
  const bars = () => Array.from({ length: count() }, (_, i) => count() - 1 - i);
  return (
    <span class="meter" data-tone={props.tone ?? "on"} aria-hidden="true">
      <For each={bars()}>
        {(level) => <i classList={{ lit: level < lit() }} style={{ "--i": String(level) }} />}
      </For>
    </span>
  );
}
