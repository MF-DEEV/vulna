import { onCleanup, onMount } from "solid-js";
import { clamp, snap, WHEEL_NOTCH_PX } from "../lib/rules";

interface Props {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  /** Page Up / Page Down step. */
  bigStep: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
  describedBy?: string | undefined;
  /** Accessible name; defaults to the visible label. */
  name?: string;
  disabled?: boolean;
}

/** Pixels of vertical drag that sweep the whole range. */
const DRAG_RANGE_PX = 160;
const SWEEP = 122.5; // 270° of a circle with r = 26.

/**
 * A rotary control: an SVG `slider` driven by vertical drag, the wheel and the
 * keyboard (arrows, Page Up/Down, Home/End).
 */
export function Knob(props: Props) {
  let svg!: SVGSVGElement;
  const set = (raw: number) => {
    if (props.disabled) return;
    const next = clamp(snap(raw, props.min, props.step), props.min, props.max);
    if (next !== props.value) props.onChange(next);
  };
  const fraction = () => (props.value - props.min) / (props.max - props.min || 1);

  const onKeyDown = (ev: KeyboardEvent) => {
    const steps: Record<string, number> = {
      ArrowUp: props.step,
      ArrowRight: props.step,
      ArrowDown: -props.step,
      ArrowLeft: -props.step,
      PageUp: props.bigStep,
      PageDown: -props.bigStep,
    };
    if (ev.key === "Home") set(props.min);
    else if (ev.key === "End") set(props.max);
    else if (ev.key in steps) set(props.value + (steps[ev.key] ?? 0));
    else return;
    ev.preventDefault();
  };

  const onPointerDown = (ev: PointerEvent) => {
    if (props.disabled) return;
    try {
      svg.setPointerCapture(ev.pointerId);
    } catch {
      // Synthetic or already released pointer; dragging still works without it.
    }
    svg.focus();
    const startY = ev.clientY;
    const startValue = props.value;
    const range = props.max - props.min;
    // A drag ends on any of these. `pointerup` alone can be missed (a click
    // whose release lands elsewhere), which would leave the knob following
    // the mouse with no button held.
    const ends = ["pointerup", "pointercancel", "lostpointercapture"] as const;
    const stop = () => {
      svg.removeEventListener("pointermove", move);
      for (const type of ends) svg.removeEventListener(type, stop);
    };
    const move = (e: PointerEvent) => {
      if (e.buttons === 0) {
        stop();
        return;
      }
      set(startValue + ((startY - e.clientY) / DRAG_RANGE_PX) * range);
    };
    svg.addEventListener("pointermove", move);
    for (const type of ends) svg.addEventListener(type, stop);
  };

  onMount(() => {
    // Not passive: the wheel turns the knob instead of scrolling the page.
    let pending = 0;
    const onWheel = (ev: WheelEvent) => {
      // Only a focused control takes the wheel, so scrolling the page past it
      // never changes a value by accident.
      if (ev.deltaY === 0 || props.disabled || document.activeElement !== svg) return;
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
      set(props.value - steps * props.step);
    };
    svg.addEventListener("wheel", onWheel, { passive: false });
    onCleanup(() => {
      svg.removeEventListener("wheel", onWheel);
    });
  });

  return (
    <div class="ctl">
      <svg
        ref={svg}
        class="knob"
        viewBox="0 0 64 64"
        role="slider"
        // Lowercase: on SVG elements the attribute name is case-sensitive.
        tabindex={props.disabled ? -1 : 0}
        aria-disabled={props.disabled ? "true" : undefined}
        aria-label={props.name ?? props.label}
        aria-valuemin={props.min}
        aria-valuemax={props.max}
        aria-valuenow={props.value}
        aria-valuetext={props.format(props.value)}
        aria-describedby={props.describedBy}
        onKeyDown={onKeyDown}
        onPointerDown={onPointerDown}
      >
        <circle
          class="knob-track"
          cx="32"
          cy="32"
          r="26"
          fill="none"
          stroke-width="2"
          stroke-dasharray={`${String(SWEEP)} 200`}
          transform="rotate(135 32 32)"
        />
        <circle
          class="knob-arc"
          cx="32"
          cy="32"
          r="26"
          fill="none"
          stroke-width="2"
          stroke-dasharray={`${String(SWEEP * fraction())} 200`}
          transform="rotate(135 32 32)"
        />
        <circle class="knob-cap" cx="32" cy="32" r="18" />
        <line
          class="knob-ptr"
          x1="32"
          y1="32"
          x2="32"
          y2="17"
          stroke-width="2"
          transform={`rotate(${String(-135 + 270 * fraction())} 32 32)`}
        />
      </svg>
      <span class="v" aria-hidden="true">
        {props.format(props.value)}
      </span>
      <span class="lbl" aria-hidden="true">
        {props.label}
      </span>
    </div>
  );
}
