import { createEffect, createSignal, on, onCleanup, onMount, untrack } from "solid-js";
import type { ModuleKind } from "../bindings/ModuleKind";
import { webglAvailable } from "../gl/common";
import { drawStaticSphere } from "../gl/fallback";
import type { MiniHandle } from "../gl/minis";
import { reducedMotion } from "../lib/motion";
import { createVisible } from "../lib/visible";

/** Shared by every MiniSphere: fires for the rule, as they happen. */
export type FireSource = (rule: string, listener: () => void) => () => void;

/**
 * A module card's small particle sphere, moving the way its module breaks
 * traffic and flaring when its rule fires. Decorative: the card's text says
 * what the module does and how often it fired.
 */
export function MiniSphere(props: {
  rule: string;
  kind: ModuleKind;
  on: boolean;
  live: boolean;
  fires: FireSource;
  /** Bigger points, for a sphere drawn larger than a card's. */
  pointScale?: number;
}) {
  let canvas!: HTMLCanvasElement;
  const [handle, setHandle] = createSignal<MiniHandle | null>(null);
  /** The same handle, for callbacks outside Solid's tracking. */
  let current: MiniHandle | null = null;
  const visible = createVisible(() => canvas);
  // A stable look per rule, from its id.
  let hash = 7;
  const name = untrack(() => props.rule);
  for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) % 997;
  const seed = hash / 997;
  const params = () => ({
    kind: props.kind,
    on: props.on,
    live: props.live,
    seed,
    pointScale: props.pointScale ?? 1,
  });

  const drawStill = () => {
    drawStaticSphere(canvas, {
      fan: false,
      tone: props.on && props.live ? "on" : "idle",
      points: 420,
    });
  };

  const [still, setStill] = createSignal(false);
  // The still picture follows the module's state and the card's size.
  createEffect(
    on([still, visible, () => props.on, () => props.live], ([isStill, shown]) => {
      if (isStill && shown) drawStill();
    }),
  );

  onMount(() => {
    if (!webglAvailable()) {
      setStill(true);
      return;
    }
    let disposed = false;
    void import("../gl/minis").then(
      ({ registerMini }) => {
        if (disposed) return;
        try {
          current = registerMini(canvas, params(), () => {
            current = null;
            setHandle(null);
            setStill(true);
          });
          setHandle(current);
        } catch {
          setStill(true);
        }
      },
      () => {
        setStill(true);
      },
    );
    onCleanup(() => {
      disposed = true;
      current?.destroy();
    });
  });

  createEffect(() => {
    const off = props.fires(props.rule, () => current?.fire());
    onCleanup(off);
  });
  createEffect(() => handle()?.update(params()));
  createEffect(() => handle()?.setRunning(visible() && !reducedMotion()));

  return <canvas ref={canvas} class="mini-sphere" aria-hidden="true" />;
}
