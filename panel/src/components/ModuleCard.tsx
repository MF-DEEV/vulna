import { createSignal, For, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatPercent } from "../lib/events";
import type { Field, Rack } from "../lib/rack";
import { ERROR_STATUSES, patchLabel } from "../lib/rules";
import { Fader } from "./Fader";
import { Knob } from "./Knob";

const METHODS = ["", "GET", "POST", "PUT", "PATCH", "DELETE"] as const;

function FieldError(props: { rack: Rack; rule: RuleConfig; field: Field }) {
  const error = () => {
    const e = props.rack.errorFor(props.rule.id);
    return e?.field === props.field ? e.message : null;
  };
  return (
    <Show when={error()}>
      {(message) => (
        <p class="field-error" role="alert" id={`${props.rule.id}-${props.field}-error`}>
          {message()}
        </p>
      )}
    </Show>
  );
}

/** One rule as a rack module: controls in the body, its endpoint on the patch cable. */
export function ModuleCard(props: { rule: RuleConfig; rack: Rack }) {
  const id = () => props.rule.id;
  const errorId = (field: Field) => {
    const e = props.rack.errorFor(id());
    return e?.field === field ? `${id()}-${field}-error` : undefined;
  };
  const [confirming, setConfirming] = createSignal(false);
  const name = () => (props.rule.module === "latency" ? "Latency" : "Error");
  const ms = (v: number) => `${String(v)} ms`;

  const commitPath = (value: string) => {
    const path = value.trim() || "**";
    if (path !== props.rule.path) props.rack.edit(id(), "path", (r) => ({ ...r, path }), true);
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
            {name()}
            <span class="sr-only">, {props.rule.enabled ? "on" : "off"}</span>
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
                value={r().delay_ms}
                min={0}
                max={Math.max(5000, r().delay_ms)}
                step={50}
                format={ms}
                describedBy={errorId("delay")}
                onChange={(v) => {
                  props.rack.edit(id(), "delay", (x) => ({ ...x, delay_ms: v }));
                }}
              />
              <Knob
                label="Jitter"
                value={r().jitter_ms}
                min={0}
                max={Math.max(1000, r().jitter_ms)}
                step={10}
                bigStep={100}
                format={ms}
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
              <div class="seg" role="group" aria-label="Status code">
                <For each={ERROR_STATUSES}>
                  {(status) => (
                    <button
                      type="button"
                      aria-pressed={r().status === status}
                      aria-describedby={errorId("status")}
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
        <Knob
          label="Fires"
          value={Math.round(props.rule.probability)}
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
        </div>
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
          aria-describedby={errorId("method")}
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
          <For each={METHODS}>{(m) => <option value={m}>{m || "any"}</option>}</For>
        </select>
        <input
          id={`${id()}-path`}
          class="mono"
          value={props.rule.path}
          spellcheck={false}
          autocomplete="off"
          aria-describedby={`${id()}-path-hint ${errorId("path") ?? ""}`.trim()}
          onChange={(ev) => {
            commitPath(ev.currentTarget.value);
          }}
          onKeyDown={(ev) => {
            if (ev.key === "Enter") commitPath(ev.currentTarget.value);
          }}
        />
        <p class="hint" id={`${id()}-path-hint`}>
          Glob: * stays in one segment, ** crosses them.
        </p>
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
          onClick={() => {
            if (confirming()) void props.rack.remove(id());
            else setConfirming(true);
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
          onClick={() => {
            props.rack.edit(id(), "enabled", (r) => ({ ...r, enabled: !r.enabled }), true);
          }}
        />
      </footer>
      <FieldError rack={props.rack} rule={props.rule} field="enabled" />
      <FieldError rack={props.rack} rule={props.rule} field="remove" />
    </article>
  );
}
