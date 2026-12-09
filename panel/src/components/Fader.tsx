import { onCleanup, onMount } from "solid-js";
import { clamp, snap, WHEEL_NOTCH_PX } from "../lib/rules";

interface Props {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
  describedBy?: string | undefined;
  /** Accessible name; defaults to the visible label. */
  name?: string;
  disabled?: boolean;
}

/** A vertical fader: a native range input, so keyboard and assistive tech work as is. */
export function Fader(props: Props) {
  let input!: HTMLInputElement;
  onMount(() => {
    let pending = 0;
    const onWheel = (ev: WheelEvent) => {
      // Only a focused control takes the wheel, so scrolling the page past it
      // never changes a value by accident.
      if (ev.deltaY === 0 || props.disabled || document.activeElement !== input) return;
      const up = ev.deltaY < 0;
      // At the end of the range, let the page scroll instead.
      if ((up && props.value >= props.max) || (!up && props.value <= props.min)) return;
      ev.preventDefault();
      // Trackpads send many small deltas; one step per notch-sized amount.
      pending +=
        ev.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? ev.deltaY : ev.deltaY * WHEEL_NOTCH_PX;
      const steps = Math.trunc(pending / WHEEL_NOTCH_PX);
      if (steps === 0) return;
      pending -= steps * WHEEL_NOTCH_PX;
      const next = clamp(
        snap(props.value - steps * props.step, props.min, props.step),
        props.min,
        props.max,
      );
      if (next !== props.value) props.onChange(next);
    };
    input.addEventListener("wheel", onWheel, { passive: false });
    onCleanup(() => {
      input.removeEventListener("wheel", onWheel);
    });
  });

  return (
    <div class="ctl">
      <div
        class="fader-wrap"
        style={{
          "--f": String((props.value - props.min) / (props.max - props.min || 1)),
        }}
      >
        <input
          ref={input}
          class="fader"
          type="range"
          min={props.min}
          max={props.max}
          step={props.step}
          value={props.value}
          aria-label={props.name ?? props.label}
          disabled={props.disabled}
          aria-valuetext={props.format(props.value)}
          aria-describedby={props.describedBy}
          onInput={(ev) => {
            props.onChange(Number(ev.currentTarget.value));
          }}
        />
      </div>
      <span class="v" aria-hidden="true">
        {props.format(props.value)}
      </span>
      <span class="lbl" aria-hidden="true">
        {props.label}
      </span>
    </div>
  );
}
