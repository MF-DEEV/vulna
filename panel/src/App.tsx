import { createSignal, onCleanup } from "solid-js";
import type { RequestEvent } from "./bindings/RequestEvent";
import { Drawer } from "./components/Drawer";
import { Log, type SelectedBy } from "./components/Log";
import { Readouts } from "./components/Readouts";
import { Scope } from "./components/Scope";
import { TopBar } from "./components/TopBar";
import { createLive } from "./lib/live";

export function App() {
  const live = createLive();
  onCleanup(live.dispose);
  const [selected, setSelected] = createSignal<RequestEvent | null>(null);
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const stacked = window.matchMedia("(max-width: 1100px)");

  const select = (event: RequestEvent, by: SelectedBy) => {
    setSelected(event);
    // On narrow screens the drawer sits below the log; bring it into view for a
    // tap or click. Keyboard users stay in the list and hear the row instead.
    if (by === "pointer" && stacked.matches) {
      document
        .getElementById("details")
        ?.scrollIntoView({ block: "start", behavior: reducedMotion ? "auto" : "smooth" });
    }
  };

  return (
    <>
      <a class="skip" href="#log">
        Skip to the request log
      </a>
      <TopBar status={live.status()} connection={live.connection()} />
      <main
        class="view"
        classList={{ stale: live.connection() !== "open" && live.status() !== null }}
      >
        <h1 class="sr-only">Monitor</h1>
        <Readouts
          live={live.connection() === "open"}
          samples={live.samples()}
          rules={live.rules()}
          armed={live.status()?.armed ?? false}
        />
        <div class="scope-head">
          <span class="lbl">Traffic, last 60 s</span>
          <div class="legend" aria-hidden="true">
            <span>
              <i class="l-pass" />
              passed
            </span>
            <span>
              <i class="l-hit" />
              broken by a module
            </span>
          </div>
        </div>
        <Scope
          events={live.events()}
          selected={selected()}
          onSelect={select}
          reducedMotion={reducedMotion}
          live={live.connection() === "open"}
        />
        <div class="split" id="log" tabIndex={-1}>
          <Log events={live.events()} selected={selected()} onSelect={select} />
          <Drawer event={selected()} />
        </div>
      </main>
    </>
  );
}
