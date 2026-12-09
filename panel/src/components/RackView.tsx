import { createMemo, createSignal, For, Show } from "solid-js";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Rack } from "../lib/rack";
import { focusById, focusModule } from "../lib/focus";
import { ModuleCard } from "./ModuleCard";

export function RackView(props: {
  rack: Rack;
  armed: boolean;
  savePath: string | null;
  online: boolean;
}) {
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
    // The buttons were disabled during the request, which dropped focus.
    if (!id) focusById(`add-kind-${kind}`);
    if (id) {
      setChoosing(false);
      // Hand focus to the new module so keyboard users land on its controls.
      focusModule(id);
    }
  };

  const openChooser = () => {
    setChoosing(true);
    focusById("add-kind-latency");
  };
  const closeChooser = () => {
    setChoosing(false);
    focusById("add-open");
  };
  /**
   * After a removal, focus the module that took its place (or the one before,
   * if it was the last), else the Add slot. The removed id may still be listed
   * until the WebSocket echo arrives, so it is filtered out here.
   */
  const afterRemove = (removed: string, position: number) => {
    const rest = ids().filter((x) => x !== removed);
    const next = rest[Math.min(position, rest.length - 1)];
    if (next) focusModule(next);
    else focusById("add-open");
  };

  return (
    <section class="rack-view" aria-labelledby="rack-title">
      <div class="rack-head">
        <div>
          <h1 id="rack-title" class="disp" tabIndex={-1}>
            Rack
          </h1>
          <p>
            Each module breaks one thing. Point it at an endpoint, set how often it fires, and watch
            the Monitor. Changes apply right away
            {props.savePath
              ? ` and are saved to ${props.savePath}`
              : " and stay in memory (saving is off)"}
            .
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
              {(rule) => (
                <ModuleCard
                  rule={rule()}
                  rack={props.rack}
                  online={props.online}
                  position={() => ids().indexOf(id)}
                  onRemoved={(position) => {
                    afterRemove(id, position);
                  }}
                />
              )}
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
                id="add-open"
                disabled={!props.online}
                onClick={openChooser}
                aria-describedby={props.rack.addError() ? "add-error" : undefined}
              >
                <span class="plus disp" aria-hidden="true">
                  +
                </span>
                <span class="mono">Add module</span>
              </button>
            }
          >
            <div
              class="slot-choose"
              role="group"
              aria-label="Add a module"
              onKeyDown={(ev) => {
                if (ev.key === "Escape") closeChooser();
              }}
            >
              <button
                type="button"
                class="btn"
                id="add-kind-latency"
                disabled={busy() || !props.online}
                onClick={() => void add("latency")}
              >
                Latency
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-error"
                disabled={busy() || !props.online}
                onClick={() => void add("error")}
              >
                Error
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-drop"
                disabled={busy() || !props.online}
                onClick={() => void add("drop")}
              >
                Drop
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-timeout"
                disabled={busy() || !props.online}
                onClick={() => void add("timeout")}
              >
                Timeout
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-bandwidth"
                disabled={busy() || !props.online}
                onClick={() => void add("bandwidth")}
              >
                Bandwidth
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-offline"
                disabled={busy() || !props.online}
                onClick={() => void add("offline")}
              >
                Offline
              </button>
              <button
                type="button"
                class="btn"
                id="add-kind-mutate"
                disabled={busy() || !props.online}
                onClick={() => void add("mutate")}
              >
                Mutate
              </button>
              <button type="button" class="btn ghost" onClick={closeChooser}>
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
