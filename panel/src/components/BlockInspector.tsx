import { createSignal, For, Show } from "solid-js";
import type { BlockConfig } from "../bindings/BlockConfig";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { Track } from "../bindings/Track";
import { MODULE_FIELDS } from "../lib/rack";
import { MODULE_NAME } from "../lib/rules";
import type { SaveError } from "../lib/scenarios";
import {
  asRule,
  defaultDisturbance,
  endOf,
  formatClock,
  isRulesBlock,
  MAX_SCENARIO_MS,
  MIN_BLOCK_MS,
  moveBlock,
  resizeBlock,
  toDisturbance,
  TRACKS,
} from "../lib/timeline";
import { Choice } from "./Choice";
import { TRACK_ICON } from "./CueList";
import { ModuleBody, ModulePatch, type ControlsProps } from "./ModuleControls";
import { TimeField } from "./TimeField";
import { StatusChip } from "./ui/StatusChip";

const KINDS: readonly ModuleKind[] = [
  "latency",
  "error",
  "drop",
  "timeout",
  "bandwidth",
  "offline",
  "mutate",
];

/** Block-level keys this inspector shows its own errors for. */
const BLOCK_FIELDS = ["name", "start_ms", "duration_ms", "rules", "track"] as const;

/** Everything about one block: when, where, and what it turns on. */
export function BlockInspector(props: {
  scenario: ScenarioConfig;
  index: number;
  readOnly: boolean;
  /** The Rack's rules, which a block can turn on instead of a module of its own. */
  rules: readonly RuleConfig[];
  error: SaveError | null;
  onChange: (next: ScenarioConfig, immediate: boolean) => void;
  onRemove: () => void;
}) {
  const [confirming, setConfirming] = createSignal(false);
  const block = () => props.scenario.block[props.index];
  const n = () => String(props.index + 1);
  const dom = () => `block@${String(props.index)}`;
  const [noRules, setNoRules] = createSignal(false);
  const errorHere = () => (props.error?.block === props.index ? props.error : null);
  const errorOn = (field: string) => (errorHere()?.field === field ? errorHere()?.message : null);
  const errorId = (field: string) => (errorOn(field) ? `${dom()}-${field}-error` : undefined);
  const otherError = () => {
    const e = errorHere();
    if (!e) return null;
    const placed =
      (BLOCK_FIELDS as readonly string[]).includes(e.field ?? "") ||
      (e.field !== null && e.field in MODULE_FIELDS && !isRulesBlockNow());
    return placed ? null : e.message;
  };
  const isRulesBlockNow = () => {
    const b = block();
    return b ? isRulesBlock(b) : false;
  };

  const replace = (next: BlockConfig, immediate: boolean) => {
    props.onChange(
      {
        ...props.scenario,
        block: props.scenario.block.map((b, i) => (i === props.index ? next : b)),
      },
      immediate,
    );
  };

  const controls: ControlsProps = {
    get rule() {
      const b = block();
      return asRule(b && !isRulesBlock(b) ? b : defaultDisturbance("offline"), dom());
    },
    get domId() {
      return dom();
    },
    get label() {
      return `Block ${n()}`;
    },
    get online() {
      return !props.readOnly;
    },
    errorFor: (field) => {
      const e = errorHere();
      return e?.field && MODULE_FIELDS[e.field] === field ? e.message : null;
    },
    onEdit: (_field, change, immediate) => {
      const current = block();
      if (!current || isRulesBlock(current)) return;
      const rule = change(asRule(current, dom()));
      replace(
        {
          ...(current.name ? { name: current.name } : {}),
          track: current.track,
          start_ms: current.start_ms,
          duration_ms: current.duration_ms,
          ...toDisturbance(rule),
        },
        immediate ?? false,
      );
    },
  };

  const setKind = (kind: ModuleKind | "rules") => {
    const b = block();
    if (!b) return;
    const when = {
      ...(b.name ? { name: b.name } : {}),
      track: b.track,
      start_ms: b.start_ms,
      duration_ms: b.duration_ms,
    };
    if (kind === "rules") {
      const first = props.rules[0];
      if (!first) {
        setNoRules(true);
        return;
      }
      replace({ ...when, rules: [first.id] }, true);
      return;
    }
    const fresh = defaultDisturbance(kind);
    // The match carries over; the module's own settings start from the Rack's defaults.
    const match = isRulesBlock(b)
      ? {}
      : {
          path: b.path,
          ...(b.method ? { method: b.method } : {}),
          ...(b.header ? { header: b.header } : {}),
        };
    replace({ ...when, ...fresh, ...match }, true);
  };

  const toggleRule = (id: string) => {
    const b = block();
    if (!b || !isRulesBlock(b)) return;
    const on = b.rules.includes(id);
    if (on && b.rules.length === 1) return;
    const rules = on ? b.rules.filter((r) => r !== id) : [...b.rules, id];
    replace({ ...b, rules }, true);
  };

  return (
    <Show when={block()}>
      {(b) => (
        <section class="insp frame" aria-labelledby="insp-title">
          <StatusChip
            class="insp-chip"
            tone="pick"
            label={`${(TRACKS.find((t) => t.track === b().track)?.label ?? b().track).toUpperCase()} TRACK`}
            icon={TRACK_ICON[b().track]}
          />
          <header class="insp-h">
            <h2 id="insp-title" class="disp" tabIndex={-1}>
              Block {n()}
              <Show when={b().name}>
                <span class="insp-sub"> {b().name}</span>
              </Show>
            </h2>
            <span class="mono insp-when">
              {formatClock(b().start_ms)} to {formatClock(endOf(b()))}
            </span>
          </header>
          <Show when={otherError()}>
            {(message) => (
              <p class="field-error" role="alert">
                {message()}
              </p>
            )}
          </Show>

          <div class="insp-body">
            <div class="insp-when-col">
              <div class="insp-grid mod-patch">
                <label class="lbl" for={`${dom()}-name`}>
                  Name
                </label>
                <input
                  id={`${dom()}-name`}
                  class="mono"
                  value={b().name ?? ""}
                  placeholder="optional"
                  maxLength={80}
                  autocomplete="off"
                  disabled={props.readOnly}
                  aria-describedby={errorId("name")}
                  aria-invalid={errorId("name") ? "true" : undefined}
                  onChange={(ev) => {
                    const name = ev.currentTarget.value.trim();
                    const next = { ...b() };
                    if (name) next.name = name;
                    else delete next.name;
                    if (name !== (b().name ?? "")) replace(next, true);
                  }}
                />
                <FieldNote id={errorId("name")} message={errorOn("name")} />
                <TimeField
                  owner={`${props.scenario.id}/${String(props.index)}`}
                  id={`${dom()}-start`}
                  label="Starts at"
                  name={`Block ${n()} start, in seconds`}
                  value={b().start_ms}
                  max={MAX_SCENARIO_MS - b().duration_ms}
                  disabled={props.readOnly}
                  serverError={errorId("start_ms")}
                  onCommit={(ms) => {
                    if (ms === undefined) return;
                    const next = moveBlock(props.scenario, props.index, ms);
                    if (next) props.onChange(next, true);
                  }}
                />
                <FieldNote id={errorId("start_ms")} message={errorOn("start_ms")} />
                <TimeField
                  owner={`${props.scenario.id}/${String(props.index)}`}
                  id={`${dom()}-duration`}
                  label="Lasts"
                  name={`Block ${n()} duration, in seconds`}
                  hint="It stops short of the next block on its track."
                  value={b().duration_ms}
                  min={MIN_BLOCK_MS}
                  max={MAX_SCENARIO_MS}
                  disabled={props.readOnly}
                  serverError={errorId("duration_ms")}
                  onCommit={(ms) => {
                    if (ms === undefined) return;
                    props.onChange(
                      resizeBlock(props.scenario, props.index, "end", b().start_ms + ms),
                      true,
                    );
                  }}
                />
                <FieldNote id={errorId("duration_ms")} message={errorOn("duration_ms")} />
              </div>

              <div class="insp-row">
                <div class="ctl insp-ctl">
                  <Choice<Track>
                    label={`Block ${n()} track`}
                    options={TRACKS.map((t) => ({ value: t.track, label: t.label }))}
                    value={b().track}
                    disabled={props.readOnly}
                    onPick={(track) => {
                      const next = moveBlock(props.scenario, props.index, b().start_ms, track);
                      if (next) props.onChange(next, true);
                    }}
                  />
                  <span class="lbl" aria-hidden="true">
                    Track
                  </span>
                </div>
                <div class="ctl insp-ctl insp-kind">
                  <Choice<ModuleKind | "rules">
                    label={`Block ${n()} turns on`}
                    options={[
                      ...KINDS.map((k) => ({ value: k, label: MODULE_NAME[k] })),
                      { value: "rules" as const, label: "Rack rules" },
                    ]}
                    value={isRulesBlock(b()) ? "rules" : (b() as { module: ModuleKind }).module}
                    disabled={props.readOnly}
                    onPick={setKind}
                  />
                  <span class="lbl" aria-hidden="true">
                    Turns on
                  </span>
                </div>
              </div>
            </div>
            <div class="insp-what">
              <Show
                when={
                  isRulesBlock(b()) && (isRulesBlock(b()) || noRules()) && props.rules.length === 0
                    ? true
                    : null
                }
              >
                <p class="note">The Rack has no rules yet.</p>
              </Show>

              <Show when={isRulesBlock(b()) ? b() : null}>
                {(rb) => (
                  <div class="insp-rules">
                    <div
                      class="chips"
                      role="group"
                      aria-label={`Rack rules block ${n()} turns on`}
                      aria-describedby={`${dom()}-rules-hint ${errorId("rules") ?? ""}`.trim()}
                    >
                      <For
                        each={[
                          ...props.rules.map((r) => r.id),
                          ...(rb() as { rules: string[] }).rules.filter(
                            (id) => !props.rules.some((r) => r.id === id),
                          ),
                        ]}
                      >
                        {(id) => {
                          const on = () => (rb() as { rules: string[] }).rules.includes(id);
                          const last = () =>
                            on() && (rb() as { rules: string[] }).rules.length === 1;
                          return (
                            <button
                              type="button"
                              class="chip mono"
                              aria-pressed={on()}
                              aria-disabled={last() ? "true" : undefined}
                              title={last() ? "At least one rule stays on" : undefined}
                              disabled={props.readOnly}
                              onClick={() => {
                                toggleRule(id);
                              }}
                            >
                              {id}
                            </button>
                          );
                        }}
                      </For>
                    </div>
                    <p class="hint" id={`${dom()}-rules-hint`}>
                      These rules fire while the block is on, with their own settings, even when
                      they are off in the Rack.
                    </p>
                    <FieldNote id={errorId("rules")} message={errorOn("rules")} />
                  </div>
                )}
              </Show>

              <Show when={!isRulesBlock(b())}>
                <div class="mod-b insp-mod">
                  <ModuleBody {...controls} />
                </div>
                <div class="mod-patch insp-patch">
                  <ModulePatch {...controls} />
                </div>
              </Show>

              <Show when={!props.readOnly}>
                <div class="insp-f">
                  <button
                    type="button"
                    class="remove mono"
                    classList={{ confirm: confirming() }}
                    onClick={() => {
                      if (!confirming()) {
                        setConfirming(true);
                        return;
                      }
                      setConfirming(false);
                      props.onRemove();
                    }}
                    onBlur={() => setConfirming(false)}
                    onKeyDown={(ev) => {
                      if (ev.key === "Escape") setConfirming(false);
                    }}
                  >
                    {confirming() ? "Confirm remove" : "Remove block"}
                    <span class="sr-only"> {n()}</span>
                  </button>
                </div>
              </Show>
            </div>
          </div>
        </section>
      )}
    </Show>
  );
}

function FieldNote(props: { id: string | undefined; message: string | null | undefined }) {
  return (
    <Show when={props.message}>
      {(message) => (
        <p class="field-error" role="alert" id={props.id}>
          {message()}
        </p>
      )}
    </Show>
  );
}
