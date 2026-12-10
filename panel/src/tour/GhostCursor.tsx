/**
 * The tour's pointer: an arrow that glides to a control, presses and lets a
 * ring out, the way the README's recordings move (scripts/demos/lib/director.ts).
 * It is decoration, hidden from assistive tech; the overlay clicks the real
 * control itself. With motion off it jumps instead of gliding, with no ring.
 */
import { animate } from "motion/mini";
import { onCleanup, onMount } from "solid-js";
import { reducedMotion } from "../lib/motion";
import { travelMs, type Point } from "./geometry";

export interface CursorControl {
  /** Moves the tip to `to`, and resolves once it is there. */
  moveTo: (to: Point) => Promise<void>;
  /** Presses down and up where it is. */
  press: () => Promise<void>;
  /** Puts it away. */
  hide: () => void;
}

/** Where the arrow's tip is inside its box. */
const TIP = { x: 3, y: 2 };
/** easeInOutCubic, as a bezier for WAAPI. */
const GLIDE = [0.65, 0, 0.35, 1] as const;

const wait = (ms: number) =>
  new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });

export function GhostCursor(props: { bind: (control: CursorControl) => void }) {
  let root!: HTMLDivElement;
  let arrow!: SVGSVGElement;
  let at: Point | null = null;
  /** Bumped by `hide()`, so a glide still running stops writing. */
  let generation = 0;
  let glide: { stop: () => void } | null = null;

  const place = (p: Point) => `translate(${String(p.x - TIP.x)}px, ${String(p.y - TIP.y)}px)`;

  const moveTo = async (to: Point) => {
    const mine = generation;
    // It comes in from just below and right of where it is going the first time.
    const from = at ?? { x: to.x + 90, y: to.y + 70 };
    if (at === null) root.style.transform = place(from);
    // Fades in through CSS (`.on`), which motion's settings stop too.
    root.classList.add("on");
    if (!reducedMotion()) {
      const ms = travelMs(from, to);
      const animation = animate(
        root,
        { transform: [place(from), place(to)] },
        { duration: ms / 1000, ease: [...GLIDE] },
      );
      glide = animation;
      await animation.finished.catch(() => undefined);
      glide = null;
    }
    if (mine !== generation) return;
    root.style.transform = place(to);
    at = to;
  };

  const press = async () => {
    arrow.classList.add("down");
    if (!reducedMotion() && at) {
      const ring = document.createElement("span");
      ring.className = "tour-ripple";
      ring.style.left = `${String(at.x)}px`;
      ring.style.top = `${String(at.y)}px`;
      root.parentElement?.append(ring);
      void animate(
        ring,
        { transform: ["scale(0.3)", "scale(1.3)"], opacity: [0.9, 0] },
        { duration: 0.42, ease: "easeOut" },
      ).finished.finally(() => {
        ring.remove();
      });
    }
    await wait(110);
    arrow.classList.remove("down");
  };

  const hide = () => {
    generation++;
    glide?.stop();
    glide = null;
    root.classList.remove("on");
    at = null;
  };

  onMount(() => {
    props.bind({ moveTo, press, hide });
  });
  onCleanup(hide);

  return (
    <div class="tour-cursor" ref={root} aria-hidden="true">
      <svg ref={arrow} width="22" height="26" viewBox="0 0 22 26">
        <path
          d="M3 2 L3 21 L8 16.5 L11.5 24 L14.8 22.5 L11.4 15.2 L18 15.2 Z"
          stroke-linejoin="round"
        />
      </svg>
    </div>
  );
}
