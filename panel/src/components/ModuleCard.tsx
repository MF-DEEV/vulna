import { createSignal, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Field, Rack } from "../lib/rack";
import { MODULE_NAME, patchLabel } from "../lib/rules";
import { fieldErrorId, ModuleBody, ModulePatch, type ControlsProps } from "./ModuleControls";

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
  const name = () => MODULE_NAME[props.rule.module];
  const controls: ControlsProps = {
    get rule() {
      return props.rule;
    },
    get domId() {
      return id();
    },
    get label() {
      return id();
    },
    get online() {
      return props.online;
    },
    errorFor: (field) => {
      const e = props.rack.errorFor(id());
      return e?.field === field ? e.message : null;
    },
    onEdit: (field, change, immediate) => {
      props.rack.edit(id(), field, change, immediate);
    },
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
        <ModuleBody {...controls} />
      </div>

      <div class="mod-patch">
        <ModulePatch {...controls} />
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
