import { IconPlus, IconPower, IconShield } from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { Rack } from "../lib/rack";
import { focusById, focusModule, REVEAL_MODULE } from "../lib/focus";
import { shownIds, type RackFilter } from "../lib/rackFilter";
import type { FireSource } from "./MiniSphere";
import { ModuleCard } from "./ModuleCard";
import { SavedTo } from "./SavedTo";
import { MODULE_ICON } from "./ui/moduleIcons";
import { StatusChip, type Icon } from "./ui/StatusChip";

/** The kinds "Add module" offers, in the Rack's order, with what each one does. */
const KINDS: readonly { kind: ModuleKind; name: string; does: string; icon: Icon }[] = [
  {
    kind: "latency",
    name: "Latency",
    does: "adds a delay, with jitter",
    icon: MODULE_ICON.latency,
  },
  {
    kind: "error",
    name: "Error",
    does: "answers 500, 503, 429 and the like",
    icon: MODULE_ICON.error,
  },
  { kind: "drop", name: "Drop", does: "cuts or holds the connection", icon: MODULE_ICON.drop },
  { kind: "timeout", name: "Timeout", does: "holds, then answers 504", icon: MODULE_ICON.timeout },
  {
    kind: "bandwidth",
    name: "Bandwidth",
    does: "throttles to 3G, EDGE and more",
    icon: MODULE_ICON.bandwidth,
  },
  { kind: "offline", name: "Offline", does: "resets connections", icon: MODULE_ICON.offline },
  { kind: "mutate", name: "Mutate", does: "corrupts JSON values", icon: MODULE_ICON.mutate },
];

export function RackView(props: {
  rack: Rack;
  armed: boolean;
  savePath: string | null;
  online: boolean;
  /** Fires per rule in the last 10 s. */
  fires: ReadonlyMap<string, number>;
  fireSource: FireSource;
  /** Rules a playing scenario's blocks turned on. */
  scenarioRules: ReadonlySet<string>;
}) {
  const [choosing, setChoosing] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [filter, setFilter] = createSignal<RackFilter>("all");
  const all = createMemo(() => props.rack.rules().map((r) => r.id));
  const byId = createMemo(() => new Map(props.rack.rules().map((r) => [r.id, r])));
  // A module switched under the On or Off filter stays until the filter
  // changes, so the switch (and focus) doesn't vanish under the pointer.
  let shownFor: RackFilter | null = null;
  const ids = createMemo<string[]>((before) => {
    const f = filter();
    const kept = f === shownFor ? new Set(before) : null;
    shownFor = f;
    return shownIds(props.rack.rules(), f, kept);
  }, []);
  // A module opened from elsewhere (⌘K, the Monitor) is shown whatever the filter.
  onMount(() => {
    const reveal = (ev: Event) => {
      const id = (ev as CustomEvent<string>).detail;
      if (ids().includes(id)) return;
      // A module that was just added isn't listed until the echo arrives; it
      // starts off, so the Off filter will show it.
      if (!byId().has(id) && filter() === "off") return;
      setFilter("all");
    };
    document.addEventListener(REVEAL_MODULE, reveal);
    onCleanup(() => {
      document.removeEventListener(REVEAL_MODULE, reveal);
    });
  });
  const on = () => props.rack.rules().filter((r) => r.enabled).length;
  const idle = () => props.rack.rules().length - on();
  const live = () => props.armed && props.online;

  const add = async (kind: ModuleKind) => {
    setBusy(true);
    const id = await props.rack.add(kind);
    setBusy(false);
    // The buttons were disabled during the request, which dropped focus.
    if (!id) focusById(`add-kind-${kind}`);
    if (id) {
      setChoosing(false);
      // A new module starts off, so it shows under All and Off.
      if (filter() === "on") setFilter("all");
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
        <div class="rack-intro">
          <h1 id="rack-title" class="view-title" tabIndex={-1}>
            Rack
          </h1>
          <p>
            Each module breaks one thing. Point it at an endpoint, set how often it fires, and watch
            the Monitor. Changes apply right away
            <SavedTo path={props.savePath} />.
          </p>
        </div>
        <div class="rack-tools">
          <p class="sr-only rack-count" aria-live="polite">
            {on()} on, {idle()} off{props.armed ? "" : ", Vulna is SAFE"}
          </p>
          <div class="rack-chips" aria-hidden="true">
            <StatusChip
              tone={on() > 0 ? "on" : "idle"}
              label={`${String(on())} ON`}
              icon={IconPower}
            />
            <StatusChip tone="idle" label={`${String(idle())} OFF`} icon={IconPower} />
            <Show when={!props.armed}>
              <StatusChip tone="idle" label="SAFE" icon={IconShield} />
            </Show>
          </div>
          <div class="filter" role="radiogroup" aria-label="Show modules">
            <For each={["all", "on", "off"] as const}>
              {(f) => (
                <button
                  type="button"
                  role="radio"
                  class="filter-b"
                  aria-checked={filter() === f}
                  tabIndex={filter() === f ? 0 : -1}
                  onClick={() => setFilter(f)}
                  onKeyDown={(ev) => {
                    const order: RackFilter[] = ["all", "on", "off"];
                    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[
                      ev.key
                    ];
                    if (step === undefined) return;
                    ev.preventDefault();
                    const next = order[(order.indexOf(f) + step + 3) % 3] ?? "all";
                    setFilter(next);
                    const group = ev.currentTarget.parentElement;
                    requestAnimationFrame(() => {
                      group?.querySelector<HTMLElement>(`[data-f="${next}"]`)?.focus();
                    });
                  }}
                  data-f={f}
                >
                  {f === "all" ? "All" : f === "on" ? "On" : "Off"}
                  <span class="filter-n" aria-hidden="true">
                    {f === "all" ? on() + idle() : f === "on" ? on() : idle()}
                  </span>
                </button>
              )}
            </For>
          </div>
        </div>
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
                  live={live()}
                  armed={props.armed}
                  fires={props.fires.get(id) ?? 0}
                  fireSource={props.fireSource}
                  viaScenario={!rule().enabled && props.scenarioRules.has(id)}
                  position={() => ids().indexOf(id)}
                  onRemoved={(position) => {
                    afterRemove(id, position);
                  }}
                />
              )}
            </Show>
          )}
        </For>
        <Show when={ids().length === 0 && all().length > 0}>
          <p class="rack-none">{filter() === "on" ? "No module is on." : "Every module is on."}</p>
        </Show>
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
                <span class="slot-plus" aria-hidden="true">
                  <IconPlus size={30} strokeWidth={1.2} />
                </span>
                <span class="slot-l">Add module</span>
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
              <For each={KINDS}>
                {(k) => (
                  <button
                    type="button"
                    class="kind"
                    id={`add-kind-${k.kind}`}
                    disabled={busy() || !props.online}
                    onClick={() => void add(k.kind)}
                  >
                    <Dynamic component={k.icon} size={20} strokeWidth={1.5} aria-hidden="true" />
                    <span class="kind-name">{k.name}</span>
                    <span class="kind-does">{k.does}</span>
                  </button>
                )}
              </For>
              <button type="button" class="btn ghost kind-cancel" onClick={closeChooser}>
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
