import { onCleanup, onMount } from "solid-js";
import { clamp, snap } from "../lib/rules";

interface Props {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
  describedBy?: string | undefined;
}

/** A vertical fader: a native range input, so keyboard and assistive tech work as is. */
export function Fader(props: Props) {
  let input!: HTMLInputElement;
  onMount(() => {
    const onWheel = (ev: WheelEvent) => {
      ev.preventDefault();
      const next = clamp(
        snap(props.value - Math.sign(ev.deltaY) * props.step, props.min, props.step),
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
      <div class="fader-wrap">
        <input
          ref={input}
          class="fader"
          type="range"
          min={props.min}
          max={props.max}
          step={props.step}
          value={props.value}
          aria-label={props.label}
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
