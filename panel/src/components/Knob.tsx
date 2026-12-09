import { For, onCleanup, onMount } from "solid-js";
import { angleFraction, SWEEP, SWEEP_START } from "../lib/knob";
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
/** A press that moves less than this is a click, not a drag. */
const CLICK_SLOP_PX = 4;
/** Ticks around the 270° sweep, lit up to the value like a level meter. */
const TICKS = 31;
/** The cap's radius in the 64-unit viewBox. */
const CAP_R = 19;
const TICK_LINES = Array.from({ length: TICKS }, (_, i) => {
  const angle = ((SWEEP_START + (i / (TICKS - 1)) * SWEEP) * Math.PI) / 180;
  const long = i % 5 === 0;
  const r1 = long ? 24 : 26;
  return {
    i,
    x1: 32 + Math.cos(angle) * r1,
    y1: 32 + Math.sin(angle) * r1,
    x2: 32 + Math.cos(angle) * 30,
    y2: 32 + Math.sin(angle) * 30,
  };
});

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
  /** Sets the value at a point on the ring; a press on the cap only focuses. */
  const setFromAngle = (x: number, y: number) => {
    const box = svg.getBoundingClientRect();
    const dx = x - (box.left + box.width / 2);
    const dy = y - (box.top + box.height / 2);
    if (Math.hypot(dx, dy) < box.width * (CAP_R / 64)) return;
    set(props.min + angleFraction(dx, dy) * (props.max - props.min));
  };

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
    const startX = ev.clientX;
    const startY = ev.clientY;
    const startValue = props.value;
    const range = props.max - props.min;
    // A press that doesn't move sets the value where it lands on the ring, so
    // the knob works without dragging (WCAG 2.5.7).
    let moved = false;
    const up = (e: PointerEvent) => {
      if (!moved) setFromAngle(e.clientX, e.clientY);
    };
    // A drag ends on any of these. `pointerup` alone can be missed (a click
    // whose release lands elsewhere), which would leave the knob following
    // the mouse with no button held.
    const ends = ["pointerup", "pointercancel", "lostpointercapture"] as const;
    const stop = () => {
      svg.removeEventListener("pointermove", move);
      svg.removeEventListener("pointerup", up);
      for (const type of ends) svg.removeEventListener(type, stop);
    };
    const move = (e: PointerEvent) => {
      if (e.buttons === 0) {
        stop();
        return;
      }
      if (
        !moved &&
        Math.abs(e.clientX - startX) < CLICK_SLOP_PX &&
        Math.abs(e.clientY - startY) < CLICK_SLOP_PX
      )
        return;
      moved = true;
      set(startValue + ((startY - e.clientY) / DRAG_RANGE_PX) * range);
    };
    svg.addEventListener("pointermove", move);
    // Before `stop`, which also listens for pointerup.
    svg.addEventListener("pointerup", up);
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
        <For each={TICK_LINES}>
          {(t) => (
            <line
              class="knob-tick"
              classList={{ lit: t.i <= Math.round(fraction() * (TICKS - 1)) && fraction() > 0 }}
              x1={t.x1}
              y1={t.y1}
              x2={t.x2}
              y2={t.y2}
            />
          )}
        </For>
        <circle class="knob-cap" cx="32" cy="32" r={CAP_R} />
        <line
          class="knob-ptr"
          x1="32"
          y1="21"
          x2="32"
          y2="15"
          stroke-width="2.5"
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
