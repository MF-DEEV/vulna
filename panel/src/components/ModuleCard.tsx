import {
  IconActivity,
  IconAlertTriangle,
  IconLoader,
  IconPower,
  IconRouteAltLeft,
  IconShield,
} from "@tabler/icons-solidjs";
import { createSignal, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Field, Rack } from "../lib/rack";
import { MODULE_NAME, patchLabel, ruleEffect } from "../lib/rules";
import { breaksRequests } from "../lib/trace";
import { MiniSphere, type FireSource } from "./MiniSphere";
import { fieldErrorId, ModuleBody, ModulePatch, type ControlsProps } from "./ModuleControls";
import { StatusChip } from "./ui/StatusChip";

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

/**
 * One rule as a rack module: a sphere that moves the way the module breaks
 * traffic, its state, its controls, and the endpoint it is patched into.
 */
export function ModuleCard(props: {
  rule: RuleConfig;
  rack: Rack;
  /** False while disconnected: edits could not be saved. */
  online: boolean;
  /** Armed and connected: the rule can fire. */
  live: boolean;
  armed: boolean;
  /** How often the rule fired in the last 10 s. */
  fires: number;
  fireSource: FireSource;
  /** Off in the Rack, but a playing scenario's block turned it on. */
  viaScenario: boolean;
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
  /** On in the Rack, or turned on by a playing scenario. */
  const active = () => props.rule.enabled || props.viaScenario;
  /** The card's name for assistive technology, e.g. "LAT-01 Latency, on". */
  const spokenName = () => {
    const on = props.viaScenario ? "turned on by a scenario" : props.rule.enabled ? "on" : "off";
    return `${id()} ${name()}, ${on}`;
  };
  /** The chip: what the module is doing right now. */
  const state = () => {
    if (props.rack.pending(id()))
      return { tone: "idle" as const, label: "SAVING", icon: IconLoader, busy: true };
    if (!active()) return { tone: "idle" as const, label: "OFF", icon: IconPower, busy: false };
    if (!props.online)
      return { tone: "idle" as const, label: "UNKNOWN", icon: IconLoader, busy: false };
    if (!props.armed)
      return { tone: "idle" as const, label: "SAFE", icon: IconShield, busy: false };
    if (props.fires === 0)
      return { tone: "idle" as const, label: "IDLE", icon: IconLoader, busy: false };
    return breaksRequests(props.rule.module)
      ? { tone: "fail" as const, label: "BREAKING", icon: IconAlertTriangle, busy: false }
      : { tone: "on" as const, label: "FIRING", icon: IconActivity, busy: false };
  };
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
      class="mod frame"
      classList={{
        off: !active(),
        hot: active() && props.live && props.fires > 0,
      }}
      aria-labelledby={`${id()}-name`}
    >
      <StatusChip
        tone={state().tone}
        label={state().label}
        icon={state().icon}
        busy={state().busy}
        class="mod-chip"
      />
      <header class="mod-h">
        <div class="mod-sphere">
          <MiniSphere
            rule={id()}
            kind={props.rule.module}
            on={active()}
            live={props.live}
            fires={props.fireSource}
          />
        </div>
        <div class="mod-title">
          <div class="id mono" aria-hidden="true">
            {id()}
          </div>
          <h2 class="name" id={`${id()}-name`} aria-label={spokenName()}>
            {name()}
          </h2>
          <p class="mod-does">{ruleEffect(props.rule)}</p>
          <Show when={props.viaScenario}>
            <p class="mod-via lbl">Turned on by a scenario</p>
          </Show>
          <Show when={active()}>
            <p class="mod-fires">
              <span class="numeral-s">{props.fires}</span>
              <span class="lbl">fires in the last 10 s</span>
            </p>
          </Show>
        </div>
      </header>

      <div class="mod-b">
        <ModuleBody {...controls} />
      </div>

      <div class="mod-patch">
        <ModulePatch {...controls} />
      </div>

      <footer class="mod-f">
        <IconRouteAltLeft size={16} strokeWidth={1.5} aria-hidden="true" class="mod-route" />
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
        <span class="sw-l mono" classList={{ on: props.rule.enabled }} aria-hidden="true">
          {props.rule.enabled ? "ON" : "OFF"}
        </span>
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
