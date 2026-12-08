import { createMemo, createSignal, For, Show } from "solid-js";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Rack } from "../lib/rack";
import { ModuleCard } from "./ModuleCard";

export function RackView(props: { rack: Rack; armed: boolean }) {
  const [choosing, setChoosing] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const ids = createMemo(() => props.rack.rules().map((r) => r.id));
  const byId = createMemo(() => new Map(props.rack.rules().map((r) => [r.id, r])));
  const on = () => props.rack.rules().filter((r) => r.enabled).length;
  const idle = () => props.rack.rules().length - on();

  const add = async (kind: ModuleKind) => {
    setBusy(true);
    const id = await props.rack.add(kind);
    setBusy(false);
    if (id) {
      setChoosing(false);
      // Hand focus to the new module so keyboard users land on its controls.
      requestAnimationFrame(() => {
        document
          .getElementById(`${id}-name`)
          ?.closest("article")
          ?.querySelector<HTMLElement>("[tabindex='0'], input, button")
          ?.focus();
      });
    }
  };

  return (
    <section class="rack-view" aria-labelledby="rack-title">
      <div class="rack-head">
        <div>
          <h1 id="rack-title" class="disp">
            Rack
          </h1>
          <p>
            Each module breaks one thing. Point it at an endpoint, set how often it fires, and watch
            the Monitor. Changes apply right away and are saved to vulna.toml.
          </p>
        </div>
        <p class="lbl rack-count" aria-live="polite">
          {on()} on, {idle()} off{props.armed ? "" : ", Vulna is SAFE"}
        </p>
      </div>
      <div class="rack">
        {/* Keyed by id: an edit replaces the rule object, and remounting the card
            would drop focus from the control being dragged. */}
        <For each={ids()}>
          {(id) => (
            <Show when={byId().get(id)}>
              {(rule) => <ModuleCard rule={rule()} rack={props.rack} />}
            </Show>
          )}
        </For>
        <div class="slot">
          <Show
            when={choosing()}
            fallback={
              <button
                type="button"
                class="slot-open"
                onClick={() => setChoosing(true)}
                aria-describedby={props.rack.addError() ? "add-error" : undefined}
              >
                <span class="plus disp" aria-hidden="true">
                  +
                </span>
                <span class="mono">Add module</span>
              </button>
            }
          >
            <div class="slot-choose" role="group" aria-label="Add a module">
              <button
                type="button"
                class="btn"
                disabled={busy()}
                onClick={() => void add("latency")}
              >
                Latency
              </button>
              <button type="button" class="btn" disabled={busy()} onClick={() => void add("error")}>
                Error
              </button>
              <button type="button" class="btn ghost" onClick={() => setChoosing(false)}>
                Cancel
              </button>
            </div>
          </Show>
          <Show when={props.rack.addError()}>
            {(message) => (
              <p class="field-error" role="alert" id="add-error">
                {message()}
              </p>
            )}
          </Show>
        </div>
      </div>
    </section>
  );
}
