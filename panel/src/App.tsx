import { createSignal, onCleanup } from "solid-js";
import type { RequestEvent } from "./bindings/RequestEvent";
import { Drawer } from "./components/Drawer";
import { Log } from "./components/Log";
import { Readouts } from "./components/Readouts";
import { Scope } from "./components/Scope";
import { TopBar } from "./components/TopBar";
import { createLive } from "./lib/live";

export function App() {
  const live = createLive();
  onCleanup(live.dispose);
  const [selected, setSelected] = createSignal<RequestEvent | null>(null);
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  return (
    <>
      <a class="skip" href="#log">
        Skip to the request log
      </a>
      <TopBar status={live.status()} connection={live.connection()} />
      <main class="view">
        <h1 class="sr-only">Monitor</h1>
        <Readouts
          events={live.events()}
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
          onSelect={setSelected}
          reducedMotion={reducedMotion}
        />
        <div class="split" id="log">
          <Log events={live.events()} selected={selected()} onSelect={setSelected} />
          <Drawer event={selected()} />
        </div>
      </main>
    </>
  );
}
