import { createSignal, For, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatMs, formatPercent } from "../lib/events";
import type { Field, Rack } from "../lib/rack";
import {
  ERROR_STATUSES,
  MAX_SEED,
  MODULE_NAME,
  MUTATIONS,
  patchLabel,
  toggleMutation,
} from "../lib/rules";
import { Fader } from "./Fader";
import { Knob } from "./Knob";
import { MutatePreview } from "./MutatePreview";

const METHODS = ["", "GET", "POST", "PUT", "PATCH", "DELETE"];

/** The usual choices, plus whatever vulna.toml uses that isn't among them. */
const statusChoices = (current: number): number[] =>
  (ERROR_STATUSES as readonly number[]).includes(current)
    ? [...ERROR_STATUSES]
    : [...ERROR_STATUSES, current];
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
  const grow = (current: number, value: number) => Math.max(current, value);
  const name = () => MODULE_NAME[props.rule.module];
  let openPreview: () => void = () => undefined;
  const [seedError, setSeedError] = createSignal<string | null>(null);

  /** An empty seed means random; anything but digits within range is refused. */
  const commitSeed = (input: HTMLInputElement) => {
    if (props.rule.module !== "mutate") return;
    const text = input.value.trim();
    const current = props.rule.seed;
    setSeedError(null);
    if (text === "") {
      if (current !== undefined)
        props.rack.edit(
          id(),
          "seed",
          (r) => {
            const next = { ...r };
            if (next.module === "mutate") delete next.seed;
            return next;
          },
          true,
        );
      return;
    }
    const seed = /^\d+$/.test(text) ? Number(text) : NaN;
    if (!Number.isSafeInteger(seed) || seed > MAX_SEED) {
      input.value = current === undefined ? "" : String(current);
      setSeedError(`A seed is a whole number from 0 to ${String(MAX_SEED)}.`);
      return;
    }
    // `007` is stored as 7; show it that way.
    input.value = String(seed);
    if (seed !== current) {
      props.rack.edit(id(), "seed", (r) => (r.module === "mutate" ? { ...r, seed } : r), true);
    }
  };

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
              <div
                class="seg"
                role="radiogroup"
                aria-label={`${id()} status code`}
                aria-describedby={errorId("status")}
                onKeyDown={(ev) => {
                  const choices = statusChoices(r().status);
                  const index = choices.indexOf(r().status);
                  const delta: Record<string, number> = {
                    ArrowRight: 1,
                    ArrowDown: 1,
                    ArrowLeft: -1,
                    ArrowUp: -1,
                  };
                  const step = delta[ev.key];
                  if (step === undefined) return;
                  ev.preventDefault();
                  const status = choices[(index + step + choices.length) % choices.length];
                  if (status === undefined) return;
                  props.rack.edit(id(), "status", (x) => ({ ...x, status }), true);
                  // Captured now: with delegated events `currentTarget` changes later.
                  const group = ev.currentTarget as HTMLElement;
                  requestAnimationFrame(() => {
                    group.querySelector<HTMLElement>(`[data-status="${String(status)}"]`)?.focus();
                  });
                }}
              >
                <For each={statusChoices(r().status)}>
                  {(status) => (
                    <button
                      type="button"
                      role="radio"
                      data-status={status}
                      aria-checked={r().status === status}
                      tabIndex={r().status === status ? 0 : -1}
                      disabled={!props.online}
                      onClick={() => {
                        props.rack.edit(id(), "status", (x) => ({ ...x, status }), true);
                      }}
                    >
                      {status}
                    </button>
                  )}
                </For>
              </div>
              <span class="lbl" aria-hidden="true">
                Status
              </span>
            </div>
          )}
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
              <label class="lbl seed-l" for={`${id()}-seed`}>
                Seed
              </label>
              <input
                id={`${id()}-seed`}
                class="mono"
                inputmode="numeric"
                autocomplete="off"
                placeholder="random"
                value={r().seed ?? ""}
                aria-label={`${id()} seed`}
                aria-describedby={`${id()}-seed-hint ${errorId("seed") ?? ""} ${seedError() ? `${id()}-seed-local` : ""}`.trim()}
                aria-invalid={errorId("seed") || seedError() ? "true" : undefined}
                disabled={!props.online}
                onChange={(ev) => {
                  commitSeed(ev.currentTarget);
                }}
                onKeyDown={(ev) => {
                  if (ev.key === "Enter") commitSeed(ev.currentTarget);
                }}
              />
              <p class="hint" id={`${id()}-seed-hint`}>
                A seed makes every response change the same way.
              </p>
              <FieldError rack={props.rack} rule={props.rule} field="seed" />
              <Show when={seedError()}>
                {(message) => (
                  <p class="field-error" role="alert" id={`${id()}-seed-local`}>
                    {message()}
                  </p>
                )}
              </Show>
            </>
          )}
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
