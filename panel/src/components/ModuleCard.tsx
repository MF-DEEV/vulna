import { createSignal, For, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatMs, formatPercent } from "../lib/events";
import type { Field, Rack } from "../lib/rack";
import {
  describeNetwork,
  DROP_MODES,
  MAX_KBPS,
  NETWORK_PROFILES,
  takesNetworkDown,
  withNetworkNumber,
  withProfile,
  ERROR_STATUSES,
  TIMEOUT_STATUSES,
  MAX_SEED,
  MODULE_NAME,
  MUTATIONS,
  patchLabel,
  toggleMutation,
} from "../lib/rules";
import { Choice, type Option } from "./Choice";
import { Fader } from "./Fader";
import { Knob } from "./Knob";
import { MutatePreview } from "./MutatePreview";
import { WholeNumberField } from "./WholeNumberField";

const METHODS = ["", "GET", "POST", "PUT", "PATCH", "DELETE"];

/** The usual choices, plus whatever vulna.toml uses that isn't among them. */
const statusChoices = (usual: readonly number[], current: number): Option<number>[] =>
  (usual.includes(current) ? usual : [...usual, current]).map((s) => ({
    value: s,
    label: String(s),
  }));
const methodChoices = (current: string | undefined): string[] =>
  current && !METHODS.includes(current) ? [...METHODS, current] : METHODS;

const fieldErrorId = (rule: string, field: Field) => `${rule}-${field}-error`;

function FieldError(props: { rack: Rack; rule: RuleConfig; field: Field }) {
  const error = () => {
    const e = props.rack.errorFor(props.rule.id);
    return e?.field === props.field ? e.message : null;
  };
  return (
    <Show when={error()}>
      {(message) => (
        <p class="field-error" role="alert" id={fieldErrorId(props.rule.id, props.field)}>
          {message()}
        </p>
      )}
    </Show>
  );
}

/** One rule as a rack module: controls in the body, its endpoint on the patch cable. */
export function ModuleCard(props: {
  rule: RuleConfig;
  rack: Rack;
  /** False while disconnected: edits could not be saved. */
  online: boolean;
  /** Where the module sits in the rack, read when removal starts. */
  position: () => number;
  /** Called after the module is removed, to put focus somewhere useful. */
  onRemoved: (position: number) => void;
}) {
  const id = () => props.rule.id;
  const errorId = (field: Field) => {
    const e = props.rack.errorFor(id());
    return e?.field === field ? fieldErrorId(id(), field) : undefined;
  };
  const [confirming, setConfirming] = createSignal(false);
  const [removing, setRemoving] = createSignal(false);
  // Ranges grow to fit a large value from vulna.toml and stay that big, so
  // turning it down never takes away the way back up.
  let delayMax = 5000;
  let jitterMax = 1000;
  let afterMax = 30000;
  const grow = (current: number, value: number) => Math.max(current, value);
  const name = () => MODULE_NAME[props.rule.module];
  let openPreview: () => void = () => undefined;
  const commitPath = (input: HTMLInputElement) => {
    const path = input.value.trim() || "**";
    if (path !== props.rule.path) props.rack.edit(id(), "path", (r) => ({ ...r, path }), true);
    // Show the path as it is stored, without stray whitespace.
    else input.value = props.rule.path;
  };

  return (
    <article
      class="mod"
      classList={{ off: !props.rule.enabled, latency: props.rule.module === "latency" }}
      aria-labelledby={`${id()}-name`}
    >
      <i class="screw a" aria-hidden="true" />
      <i class="screw b" aria-hidden="true" />
      <i class="screw c" aria-hidden="true" />
      <i class="screw d" aria-hidden="true" />
      <header class="mod-h">
        <div>
          <div class="id mono">{id()}</div>
          <h2 class="name" id={`${id()}-name`}>
            <span class="sr-only">{id()} </span>
            {name()}
            <span class="sr-only">{props.rule.enabled ? ", on" : ", off"}</span>
          </h2>
        </div>
        <span class="mod-state mono">
          {props.rack.pending(id()) ? "saving…" : props.rule.enabled ? "on" : "off"}
        </span>
        <span class="led" aria-hidden="true" />
      </header>

      <div class="mod-b">
        <Show when={props.rule.module === "latency" ? props.rule : null}>
          {(r) => (
            <>
              <Fader
                label="Delay"
                name={`${id()} delay`}
                disabled={!props.online}
                value={r().delay_ms}
                min={0}
                max={(delayMax = grow(delayMax, r().delay_ms))}
                step={50}
                format={formatMs}
                describedBy={errorId("delay")}
                onChange={(v) => {
                  props.rack.edit(id(), "delay", (x) => ({ ...x, delay_ms: v }));
                }}
              />
              <Knob
                label="Jitter"
                name={`${id()} jitter`}
                disabled={!props.online}
                value={r().jitter_ms}
                min={0}
                max={(jitterMax = grow(jitterMax, r().jitter_ms))}
                step={10}
                bigStep={100}
                format={formatMs}
                describedBy={errorId("jitter")}
                onChange={(v) => {
                  props.rack.edit(id(), "jitter", (x) => ({ ...x, jitter_ms: v }));
                }}
              />
            </>
          )}
        </Show>
        <Show when={props.rule.module === "error" ? props.rule : null}>
          {(r) => (
            <div class="ctl">
              <Choice
                label={`${id()} status code`}
                options={statusChoices(ERROR_STATUSES, r().status)}
                value={r().status}
                disabled={!props.online}
                describedBy={errorId("status")}
                onPick={(status) => {
                  props.rack.edit(id(), "status", (x) => ({ ...x, status }), true);
                }}
              />
              <span class="lbl" aria-hidden="true">
                Status
              </span>
            </div>
          )}
        </Show>
        <Show when={props.rule.module === "drop" ? props.rule : null}>
          {(r) => (
            <div class="ctl">
              <Choice
                label={`${id()} how the connection breaks`}
                options={DROP_MODES}
                value={r().mode}
                disabled={!props.online}
                describedBy={errorId("mode")}
                onPick={(mode) => {
                  props.rack.edit(
                    id(),
                    "mode",
                    (x) => {
                      if (x.module !== "drop") return x;
                      const next = { ...x, mode };
                      // `after_bytes` only goes with a mid-body cut.
                      if (mode !== "mid_body") delete next.after_bytes;
                      return next;
                    },
                    true,
                  );
                }}
              />
              <span class="lbl" aria-hidden="true">
                Breaks
              </span>
            </div>
          )}
        </Show>
        <Show when={props.rule.module === "timeout" ? props.rule : null}>
          {(r) => (
            <>
              <Fader
                label="After"
                name={`${id()} gives up after`}
                disabled={!props.online}
                value={r().after_ms}
                min={50}
                max={(afterMax = grow(afterMax, r().after_ms))}
                step={50}
                format={formatMs}
                describedBy={errorId("after")}
                onChange={(v) => {
                  props.rack.edit(id(), "after", (x) =>
                    x.module === "timeout" ? { ...x, after_ms: v } : x,
                  );
                }}
              />
              <div class="ctl">
                <Choice
                  label={`${id()} status code`}
                  options={statusChoices(TIMEOUT_STATUSES, r().status)}
                  value={r().status}
                  disabled={!props.online}
                  describedBy={errorId("status")}
                  onPick={(status) => {
                    props.rack.edit(
                      id(),
                      "status",
                      (x) => (x.module === "timeout" ? { ...x, status } : x),
                      true,
                    );
                  }}
                />
                <span class="lbl" aria-hidden="true">
                  Answers
                </span>
              </div>
            </>
          )}
        </Show>
        <Show when={props.rule.module === "bandwidth" ? props.rule : null}>
          {(r) => (
            <div class="ctl net">
              <Choice
                label={`${id()} network`}
                options={NETWORK_PROFILES}
                value={r().profile}
                disabled={!props.online}
                describedBy={`${id()}-network ${errorId("profile") ?? ""}`.trim()}
                onPick={(profile) => {
                  props.rack.edit(id(), "profile", (x) => withProfile(x, profile), true);
                }}
              />
              <span class="lbl" aria-hidden="true">
                Network
              </span>
              <p class="readout mono" id={`${id()}-network`}>
                {describeNetwork(r())}
              </p>
            </div>
          )}
        </Show>
        <Show when={props.rule.module === "offline" ? props.rule : null}>
          <p class="readout offline-note" id={`${id()}-offline`}>
            {takesNetworkDown(props.rule)
              ? "Takes the network down: resets new connections and the ones already open. Nothing reaches the upstream."
              : "Resets the connection of each matching request. Nothing reaches the upstream."}
          </p>
        </Show>
        <Show when={props.rule.module === "mutate" ? props.rule : null}>
          {(r) => (
            <>
              <div class="ctl muts">
                <div
                  class="chips"
                  role="group"
                  aria-label={`${id()} mutations`}
                  aria-describedby={errorId("mutations")}
                >
                  <For each={MUTATIONS}>
                    {(m) => {
                      const on = () => r().mutations.includes(m.kind);
                      const last = () => on() && r().mutations.length === 1;
                      return (
                        <button
                          type="button"
                          class="chip"
                          aria-pressed={on()}
                          aria-disabled={last() ? "true" : undefined}
                          title={last() ? "At least one mutation stays on" : undefined}
                          disabled={!props.online}
                          onClick={() => {
                            if (last()) return;
                            props.rack.edit(
                              id(),
                              "mutations",
                              (x) =>
                                x.module === "mutate"
                                  ? { ...x, mutations: toggleMutation(x.mutations, m.kind) }
                                  : x,
                              true,
                            );
                          }}
                        >
                          {m.label}
                        </button>
                      );
                    }}
                  </For>
                </div>
                <span class="lbl" aria-hidden="true">
                  Mutations
                </span>
              </div>
              <Knob
                label="Values"
                name={`${id()} share of values changed`}
                disabled={!props.online}
                value={r().rate}
                min={0}
                max={100}
                step={1}
                bigStep={10}
                format={(v) => formatPercent(v)}
                describedBy={errorId("rate")}
                onChange={(v) => {
                  props.rack.edit(id(), "rate", (x) =>
                    x.module === "mutate" ? { ...x, rate: v } : x,
                  );
                }}
              />
            </>
          )}
        </Show>
        <Knob
          label="Fires"
          name={`${id()} fires`}
          disabled={!props.online}
          value={props.rule.probability}
          min={0}
          max={100}
          step={1}
          bigStep={10}
          format={(v) => formatPercent(v)}
          describedBy={errorId("probability")}
          onChange={(v) => {
            props.rack.edit(id(), "probability", (x) => ({ ...x, probability: v }));
          }}
        />
        <div class="mod-errors">
          <FieldError rack={props.rack} rule={props.rule} field="delay" />
          <FieldError rack={props.rack} rule={props.rule} field="jitter" />
          <FieldError rack={props.rack} rule={props.rule} field="status" />
          <FieldError rack={props.rack} rule={props.rule} field="probability" />
          <FieldError rack={props.rack} rule={props.rule} field="mutations" />
          <FieldError rack={props.rack} rule={props.rule} field="rate" />
          <FieldError rack={props.rack} rule={props.rule} field="mode" />
          <FieldError rack={props.rack} rule={props.rule} field="after" />
          <FieldError rack={props.rack} rule={props.rule} field="profile" />
        </div>
        <Show when={props.rule.module === "mutate" ? props.rule : null}>
          {(r) => (
            <>
              <button
                type="button"
                class="btn small preview-open"
                disabled={!props.online}
                onClick={() => {
                  openPreview();
                }}
              >
                Preview on a sample<span class="sr-only"> for {id()}</span>
              </button>
              <MutatePreview
                rule={r()}
                online={props.online}
                bindOpen={(open) => {
                  openPreview = open;
                }}
                onKeepSeed={(seed) => {
                  props.rack.edit(
                    id(),
                    "seed",
                    (x) => (x.module === "mutate" ? { ...x, seed } : x),
                    true,
                  );
                }}
              />
            </>
          )}
        </Show>
      </div>

      <div class="mod-patch">
        <label class="lbl" for={`${id()}-method`}>
          Method
        </label>
        <label class="lbl" for={`${id()}-path`}>
          Path
        </label>
        <select
          id={`${id()}-method`}
          class="mono"
          value={props.rule.method ?? ""}
          aria-label={`${id()} method`}
          aria-describedby={errorId("method")}
          disabled={!props.online}
          onChange={(ev) => {
            const method = ev.currentTarget.value;
            props.rack.edit(
              id(),
              "method",
              (r) => {
                const next = { ...r };
                if (method) next.method = method;
                else delete next.method;
                return next;
              },
              true,
            );
          }}
        >
          <For each={methodChoices(props.rule.method)}>
            {(m) => <option value={m}>{m || "any"}</option>}
          </For>
        </select>
        <input
          id={`${id()}-path`}
          class="mono"
          value={props.rule.path}
          spellcheck={false}
          autocomplete="off"
          aria-label={`${id()} path`}
          aria-describedby={`${id()}-path-hint ${errorId("path") ?? ""}`.trim()}
          aria-invalid={errorId("path") ? "true" : undefined}
          disabled={!props.online}
          onChange={(ev) => {
            commitPath(ev.currentTarget);
          }}
          onKeyDown={(ev) => {
            if (ev.key === "Enter") commitPath(ev.currentTarget);
          }}
        />
        <p class="hint" id={`${id()}-path-hint`}>
          Glob: * stays in one segment, ** crosses them.
        </p>
        <Show when={props.rule.module === "mutate" ? props.rule : null}>
          {(r) => (
            <>
              <WholeNumberField
                id={`${id()}-seed`}
                label="Seed"
                name={`${id()} seed`}
                placeholder="random"
                hint="A seed makes every response change the same way."
                noun="A seed"
                max={MAX_SEED}
                value={r().seed}
                disabled={!props.online}
                serverError={errorId("seed")}
                onCommit={(seed) => {
                  props.rack.edit(
                    id(),
                    "seed",
                    (x) => {
                      if (x.module !== "mutate") return x;
                      const next = { ...x };
                      if (seed === undefined) delete next.seed;
                      else next.seed = seed;
                      return next;
                    },
                    true,
                  );
                }}
              />
              <FieldError rack={props.rack} rule={props.rule} field="seed" />
            </>
          )}
        </Show>
        <Show
          when={props.rule.module === "drop" && props.rule.mode === "mid_body" ? props.rule : null}
        >
          {(r) => (
            <>
              <WholeNumberField
                id={`${id()}-after-bytes`}
                label="Cut after"
                name={`${id()} bytes sent before the cut`}
                placeholder="halfway"
                hint="Body bytes sent before the cut. Empty: halfway through."
                noun="A byte count"
                max={MAX_SEED}
                value={r().after_bytes}
                disabled={!props.online}
                serverError={errorId("afterBytes")}
                onCommit={(after) => {
                  props.rack.edit(
                    id(),
                    "afterBytes",
                    (x) => {
                      if (x.module !== "drop") return x;
                      const next = { ...x };
                      if (after === undefined) delete next.after_bytes;
                      else next.after_bytes = after;
                      return next;
                    },
                    true,
                  );
                }}
              />
              <FieldError rack={props.rack} rule={props.rule} field="afterBytes" />
            </>
          )}
        </Show>
        <Show
          when={
            props.rule.module === "bandwidth" && props.rule.profile === "custom" ? props.rule : null
          }
        >
          {(r) => {
            const set =
              (key: "down_kbps" | "up_kbps" | "latency_ms") => (value: number | undefined) => {
                props.rack.edit(
                  id(),
                  key === "down_kbps" ? "downKbps" : key === "up_kbps" ? "upKbps" : "latencyMs",
                  (x) => withNetworkNumber(x, key, value),
                  true,
                );
              };
            return (
              <>
                <WholeNumberField
                  id={`${id()}-down`}
                  label="Down kbps"
                  name={`${id()} download rate in kilobits per second`}
                  placeholder="required"
                  hint="Download rate, 1 to 10 000 000 kbps."
                  noun="A rate"
                  min={1}
                  max={MAX_KBPS}
                  value={r().down_kbps}
                  disabled={!props.online}
                  serverError={errorId("downKbps")}
                  onCommit={set("down_kbps")}
                />
                <FieldError rack={props.rack} rule={props.rule} field="downKbps" />
                <WholeNumberField
                  id={`${id()}-up`}
                  label="Up kbps"
                  name={`${id()} upload rate in kilobits per second`}
                  placeholder="same as down"
                  hint="Upload rate. Empty: the download rate."
                  noun="A rate"
                  min={1}
                  max={MAX_KBPS}
                  value={r().up_kbps}
                  disabled={!props.online}
                  serverError={errorId("upKbps")}
                  onCommit={set("up_kbps")}
                />
                <FieldError rack={props.rack} rule={props.rule} field="upKbps" />
                <WholeNumberField
                  id={`${id()}-rtt`}
                  label="Round trip ms"
                  name={`${id()} round trip in milliseconds`}
                  placeholder="0"
                  hint="Added before each response. Empty: none."
                  noun="A round trip"
                  max={3_600_000}
                  value={r().latency_ms}
                  disabled={!props.online}
                  serverError={errorId("latencyMs")}
                  onCommit={set("latency_ms")}
                />
                <FieldError rack={props.rack} rule={props.rule} field="latencyMs" />
              </>
            );
          }}
        </Show>
        <FieldError rack={props.rack} rule={props.rule} field="method" />
        <FieldError rack={props.rack} rule={props.rule} field="path" />
      </div>

      <footer class="mod-f">
        <span class="jack" aria-hidden="true" />
        <span class="pt mono" title={patchLabel(props.rule)}>
          {patchLabel(props.rule)}
        </span>
        <button
          type="button"
          class="remove mono"
          classList={{ confirm: confirming() }}
          disabled={removing() || !props.online}
          onKeyDown={(ev) => {
            if (ev.key === "Escape") setConfirming(false);
          }}
          onClick={(ev) => {
            if (!confirming()) {
              setConfirming(true);
              return;
            }
            setRemoving(true);
            const position = props.position();
            const button = ev.currentTarget;
            void props.rack.remove(id()).then((removed) => {
              setRemoving(false);
              setConfirming(false);
              if (removed) props.onRemoved(position);
              // It was disabled during the request, which dropped focus.
              else
                requestAnimationFrame(() => {
                  button.focus();
                });
            });
          }}
          onBlur={() => setConfirming(false)}
          aria-describedby={errorId("remove")}
        >
          {confirming() ? "Confirm remove" : "Remove"}
          <span class="sr-only"> {id()}</span>
        </button>
        <button
          type="button"
          class="sw"
          role="switch"
          aria-checked={props.rule.enabled}
          aria-label={`${id()} on`}
          aria-describedby={errorId("enabled")}
          disabled={!props.online}
          onClick={() => {
            props.rack.toggle(id());
          }}
        />
      </footer>
      <FieldError rack={props.rack} rule={props.rule} field="enabled" />
      <FieldError rack={props.rack} rule={props.rule} field="remove" />
    </article>
  );
}
