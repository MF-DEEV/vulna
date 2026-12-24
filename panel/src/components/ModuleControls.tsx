import { For, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatMs, formatPercent } from "../lib/events";
import type { Field } from "../lib/rack";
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
  MUTATIONS,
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

/**
 * The controls of one disturbance, shared by the Rack's modules and the
 * scenario block inspector. Blocks carry no id or on/off switch; the
 * inspector hands them in as a rule and strips those on the way out.
 */
export interface ControlsProps {
  rule: RuleConfig;
  /** Prefix for element ids. */
  domId: string;
  /** Prefix for accessible names, e.g. "LAT-01" or "Block 3". */
  label: string;
  /** False while edits can't be saved: offline, or a read-only preset. */
  online: boolean;
  /** The saved error for `field`, if that is where the last one landed. */
  errorFor: (field: Field) => string | null;
  onEdit: (field: Field, change: (rule: RuleConfig) => RuleConfig, immediate?: boolean) => void;
}

export const fieldErrorId = (domId: string, field: Field) => `${domId}-${field}-error`;

function FieldError(props: ControlsProps & { field: Field }) {
  return (
    <Show when={props.errorFor(props.field)}>
      {(message) => (
        <p class="field-error" role="alert" id={fieldErrorId(props.domId, props.field)}>
          {message()}
        </p>
      )}
    </Show>
  );
}

/** Faders, knobs and pickers: the module's body. */
export function ModuleBody(props: ControlsProps) {
  const errorId = (field: Field) =>
    props.errorFor(field) ? fieldErrorId(props.domId, field) : undefined;
  // Ranges grow to fit a large value from vulna.toml and stay that big, so
  // turning it down never takes away the way back up.
  let delayMax = 5000;
  let jitterMax = 1000;
  let afterMax = 30000;
  const grow = (current: number, value: number) => Math.max(current, value);
  let openPreview: () => void = () => undefined;
  return (
    <>
      <Show when={props.rule.module === "latency" ? props.rule : null}>
        {(r) => (
          <>
            <Fader
              label="Delay"
              name={`${props.label} delay`}
              disabled={!props.online}
              value={r().delay_ms}
              min={0}
              max={(delayMax = grow(delayMax, r().delay_ms))}
              step={50}
              format={formatMs}
              describedBy={errorId("delay")}
              onChange={(v) => {
                props.onEdit("delay", (x) => ({ ...x, delay_ms: v }));
              }}
            />
            <Knob
              label="Jitter"
              name={`${props.label} jitter`}
              disabled={!props.online}
              value={r().jitter_ms}
              min={0}
              max={(jitterMax = grow(jitterMax, r().jitter_ms))}
              step={10}
              bigStep={100}
              format={formatMs}
              describedBy={errorId("jitter")}
              onChange={(v) => {
                props.onEdit("jitter", (x) => ({ ...x, jitter_ms: v }));
              }}
            />
          </>
        )}
      </Show>
      <Show when={props.rule.module === "error" ? props.rule : null}>
        {(r) => (
          <div class="ctl">
            <Choice
              label={`${props.label} status code`}
              options={statusChoices(ERROR_STATUSES, r().status)}
              value={r().status}
              disabled={!props.online}
              describedBy={errorId("status")}
              onPick={(status) => {
                props.onEdit("status", (x) => ({ ...x, status }), true);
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
              label={`${props.label} how the connection breaks`}
              options={DROP_MODES}
              value={r().mode}
              disabled={!props.online}
              describedBy={errorId("mode")}
              onPick={(mode) => {
                props.onEdit(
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
              name={`${props.label} gives up after`}
              disabled={!props.online}
              value={r().after_ms}
              min={50}
              max={(afterMax = grow(afterMax, r().after_ms))}
              step={50}
              format={formatMs}
              describedBy={errorId("after")}
              onChange={(v) => {
                props.onEdit("after", (x) => (x.module === "timeout" ? { ...x, after_ms: v } : x));
              }}
            />
            <div class="ctl">
              <Choice
                label={`${props.label} answers with status code`}
                options={statusChoices(TIMEOUT_STATUSES, r().status)}
                value={r().status}
                disabled={!props.online}
                describedBy={errorId("status")}
                onPick={(status) => {
                  props.onEdit(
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
              label={`${props.label} network`}
              options={NETWORK_PROFILES}
              value={r().profile}
              disabled={!props.online}
              describedBy={`${props.domId}-network ${errorId("profile") ?? ""}`.trim()}
              onPick={(profile) => {
                props.onEdit("profile", (x) => withProfile(x, profile), true);
              }}
            />
            <span class="lbl" aria-hidden="true">
              Network
            </span>
            <p class="readout mono" id={`${props.domId}-network`}>
              {describeNetwork(r())}
            </p>
          </div>
        )}
      </Show>
      <Show when={props.rule.module === "offline" ? props.rule : null}>
        <p class="readout offline-note" id={`${props.domId}-offline`}>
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
                aria-label={`${props.label} mutations`}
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
                          props.onEdit(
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
              name={`${props.label} share of values changed`}
              disabled={!props.online}
              value={r().rate}
              min={0}
              max={100}
              step={1}
              bigStep={10}
              format={(v) => formatPercent(v)}
              describedBy={errorId("rate")}
              onChange={(v) => {
                props.onEdit("rate", (x) => (x.module === "mutate" ? { ...x, rate: v } : x));
              }}
            />
          </>
        )}
      </Show>
      <Knob
        label="Fires"
        name={`${props.label} fires`}
        disabled={!props.online}
        value={props.rule.probability}
        min={0}
        max={100}
        step={1}
        bigStep={10}
        format={(v) => formatPercent(v)}
        describedBy={errorId("probability")}
        onChange={(v) => {
          props.onEdit("probability", (x) => ({ ...x, probability: v }));
        }}
      />
      <div class="mod-errors">
        <FieldError {...props} field="delay" />
        <FieldError {...props} field="jitter" />
        <FieldError {...props} field="status" />
        <FieldError {...props} field="probability" />
        <FieldError {...props} field="mutations" />
        <FieldError {...props} field="rate" />
        <FieldError {...props} field="mode" />
        <FieldError {...props} field="after" />
        <FieldError {...props} field="profile" />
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
              Preview on a sample<span class="sr-only"> for {props.label}</span>
            </button>
            <MutatePreview
              rule={r()}
              domId={props.domId}
              label={props.label}
              online={props.online}
              bindOpen={(open) => {
                openPreview = open;
              }}
              onKeepSeed={(seed) => {
                props.onEdit("seed", (x) => (x.module === "mutate" ? { ...x, seed } : x), true);
              }}
            />
          </>
        )}
      </Show>
    </>
  );
}

/** Method, path and the module's number fields: its patch panel. */
export function ModulePatch(props: ControlsProps) {
  const errorId = (field: Field) =>
    props.errorFor(field) ? fieldErrorId(props.domId, field) : undefined;
  const commitPath = (input: HTMLInputElement) => {
    const path = input.value.trim() || "**";
    if (path !== props.rule.path) props.onEdit("path", (r) => ({ ...r, path }), true);
    // Show the path as it is stored, without stray whitespace.
    else input.value = props.rule.path;
  };
  return (
    <>
      <label class="lbl" for={`${props.domId}-method`}>
        Method
      </label>
      <label class="lbl" for={`${props.domId}-path`}>
        Path
      </label>
      <select
        id={`${props.domId}-method`}
        class="mono"
        value={props.rule.method ?? ""}
        aria-label={`${props.label} method`}
        aria-describedby={errorId("method")}
        disabled={!props.online}
        onChange={(ev) => {
          const method = ev.currentTarget.value;
          props.onEdit(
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
        id={`${props.domId}-path`}
        class="mono"
        value={props.rule.path}
        spellcheck={false}
        autocomplete="off"
        aria-label={`${props.label} path`}
        aria-describedby={`${props.domId}-path-hint ${errorId("path") ?? ""}`.trim()}
        aria-invalid={errorId("path") ? "true" : undefined}
        disabled={!props.online}
        onChange={(ev) => {
          commitPath(ev.currentTarget);
        }}
        onKeyDown={(ev) => {
          if (ev.key === "Enter") commitPath(ev.currentTarget);
        }}
      />
      <p class="hint" id={`${props.domId}-path-hint`}>
        Glob: * stays in one segment, ** crosses them.
      </p>
      <Show when={props.rule.module === "mutate" ? props.rule : null}>
        {(r) => (
          <>
            <WholeNumberField
              id={`${props.domId}-seed`}
              label="Seed"
              name={`${props.label} seed`}
              placeholder="random"
              hint="A seed makes every response change the same way."
              noun="A seed"
              max={MAX_SEED}
              value={r().seed}
              disabled={!props.online}
              serverError={errorId("seed")}
              onCommit={(seed) => {
                props.onEdit(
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
            <FieldError {...props} field="seed" />
          </>
        )}
      </Show>
      <Show
        when={props.rule.module === "drop" && props.rule.mode === "mid_body" ? props.rule : null}
      >
        {(r) => (
          <>
            <WholeNumberField
              id={`${props.domId}-after-bytes`}
              label="Cut after"
              name={`${props.label} bytes sent before the cut`}
              placeholder="halfway"
              hint="Body bytes sent before the cut. Empty: halfway through."
              noun="A byte count"
              max={MAX_SEED}
              value={r().after_bytes}
              disabled={!props.online}
              serverError={errorId("afterBytes")}
              onCommit={(after) => {
                props.onEdit(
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
            <FieldError {...props} field="afterBytes" />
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
              props.onEdit(
                key === "down_kbps" ? "downKbps" : key === "up_kbps" ? "upKbps" : "latencyMs",
                (x) => withNetworkNumber(x, key, value),
                true,
              );
            };
          return (
            <>
              <WholeNumberField
                id={`${props.domId}-down`}
                label="Down kbps"
                name={`${props.label} download rate in kilobits per second`}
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
              <FieldError {...props} field="downKbps" />
              <WholeNumberField
                id={`${props.domId}-up`}
                label="Up kbps"
                name={`${props.label} upload rate in kilobits per second`}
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
              <FieldError {...props} field="upKbps" />
              <WholeNumberField
                id={`${props.domId}-rtt`}
                label="Round trip ms"
                name={`${props.label} round trip in milliseconds`}
                placeholder="0"
                hint="Added before each response. Empty: none."
                noun="A round trip"
                max={3_600_000}
                value={r().latency_ms}
                disabled={!props.online}
                serverError={errorId("latencyMs")}
                onCommit={set("latency_ms")}
              />
              <FieldError {...props} field="latencyMs" />
            </>
          );
        }}
      </Show>
      <FieldError {...props} field="method" />
      <FieldError {...props} field="path" />
    </>
  );
}
