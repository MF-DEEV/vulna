import { createEffect, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import type { HeroScene } from "../gl/hero";
import { webglAvailable } from "../gl/common";
import { drawStaticSphere } from "../gl/fallback";
import { chaosLabel, formatMs, statusText } from "../lib/events";
import type { EventFeed } from "../lib/feed";
import { reducedMotion } from "../lib/motion";
import { createVisible } from "../lib/visible";

/**
 * The Monitor's particle sphere, with requests flowing into its core. The
 * WebGL scene loads on demand, stops while off screen, holds still under
 * reduced motion and turns into a still picture without WebGL. It is a picture
 * for assistive technology; the request log is the list to pick from.
 */
export function HeroSphere(props: {
  feed: EventFeed;
  armed: boolean;
  online: boolean;
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent) => void;
}) {
  let canvas!: HTMLCanvasElement;
  let wrap!: HTMLDivElement;
  const [scene, setScene] = createSignal<HeroScene | null>(null);
  /** The same scene, for callbacks outside Solid's tracking. */
  let current: HeroScene | null = null;
  const [still, setStill] = createSignal(false);
  const [tip, setTip] = createSignal<{ text: string; x: number; y: number } | null>(null);
  const visible = createVisible(() => wrap);

  // The still picture gets a canvas of its own: once WebGL has had the scene's
  // canvas, a 2D context can no longer be taken from it.
  let stillCanvas!: HTMLCanvasElement;
  const drawStill = () => {
    drawStaticSphere(stillCanvas, {
      fan: true,
      tone: !props.online ? "fail" : props.armed ? "on" : "idle",
    });
  };

  onMount(() => {
    if (!webglAvailable()) {
      setStill(true);
      return;
    }
    let disposed = false;
    void import("../gl/hero").then(
      ({ createHeroScene }) => {
        if (disposed) return;
        try {
          const created = createHeroScene(canvas, {
            onHover: (event, x, y) => {
              setTip(
                event
                  ? {
                      text: `${event.method} ${event.path}  ${statusText(event)}  ${formatMs(event.total_ms)}  ${chaosLabel(event)}`,
                      x,
                      y,
                    }
                  : null,
              );
            },
            onPick: (event) => {
              props.onSelect(event);
            },
            onFail: () => {
              current = null;
              setScene(null);
              setStill(true);
            },
          });
          current = created;
          setScene(created);
        } catch {
          setStill(true);
        }
      },
      () => {
        // The chunk didn't load (an old tab after an upgrade, say): the still picture.
        setStill(true);
      },
    );
    const off = props.feed.subscribe(({ events, initial }) => {
      if (!initial) current?.push(events);
    });
    onCleanup(() => {
      disposed = true;
      off();
      current?.destroy();
    });
  });

  // Esc puts the tooltip away without moving the pointer.
  createEffect(() => {
    if (!tip()) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setTip(null);
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      window.removeEventListener("keydown", onKey);
    });
  });
  createEffect(() => {
    scene()?.setState({
      armed: props.armed,
      online: props.online,
      selectedSeq: props.selected?.seq ?? null,
    });
  });
  createEffect(() => {
    const s = scene();
    if (!s) return;
    s.setReduced(reducedMotion());
    s.setRunning(visible() && !reducedMotion());
  });
  createEffect(
    on([still, visible, () => props.armed, () => props.online], ([isStill, shown]) => {
      // Redrawn when the state it shows changes, or the canvas is shown again.
      if (isStill && shown) drawStill();
    }),
  );
  onMount(() => {
    const resize = new ResizeObserver(() => {
      if (still()) drawStill();
    });
    resize.observe(wrap);
    onCleanup(() => {
      resize.disconnect();
    });
  });

  return (
    <div class="sphere" ref={wrap} classList={{ still: still() }}>
      <canvas
        ref={canvas}
        role="img"
        hidden={still()}
        aria-label="Live traffic as a sphere of particles. Each request flows into the core along a filament; requests a module broke turn red-orange, slow ones drift and mutated ones glitch. Pick a request in the log below to read it."
      />
      <canvas
        ref={stillCanvas}
        role="img"
        hidden={!still()}
        aria-label="Live traffic as a sphere of particles, drawn still. Pick a request in the log below to read it."
      />
      <Show when={tip()}>
        {(t) => (
          <div
            class="sphere-tip"
            aria-hidden="true"
            style={{ left: `${String(t().x)}px`, top: `${String(t().y)}px` }}
          >
            {t().text}
          </div>
        )}
      </Show>
    </div>
  );
}
