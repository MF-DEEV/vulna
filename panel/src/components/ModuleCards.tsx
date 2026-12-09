import {
  IconActivity,
  IconAdjustmentsHorizontal,
  IconAlertTriangle,
  IconLoader,
  IconPower,
  IconShield,
} from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, Show } from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import { formatPercent, ruleTarget } from "../lib/events";
import { MODULE_NAME, ruleEffect } from "../lib/rules";
import { breaksRequests } from "../lib/trace";
import { MiniSphere, type FireSource } from "./MiniSphere";
import { StatusChip } from "./ui/StatusChip";

/** Cards shown at most; the rest are counted. */
const MAX_CARDS = 4;

/**
 * The modules that are on, each as a card with its own particle sphere, after
 * the reference's agent cards: a state chip, what the module does, how often
 * it fired in the last 10 s, a switch and a way into the Rack.
 */
export function ModuleCards(props: {
  rules: readonly RuleConfig[];
  /** Rules a playing scenario's blocks turned on. */
  scenarioRules: ReadonlySet<string>;
  /** Fires per rule in the last 10 s. */
  fires: ReadonlyMap<string, number>;
  armed: boolean;
  online: boolean;
  fireSource: FireSource;
  onToggle: (id: string) => void;
  onOpen: (id: string) => void;
  onRack: () => void;
}) {
  /** Rules switched off from their card stay, so the switch can turn them back on. */
  const [kept, setKept] = createSignal<ReadonlySet<string>>(new Set());
  // In the Rack's order, which doesn't change under the pointer.
  const shown = createMemo(() => {
    const viaScenario = props.scenarioRules;
    const keep = kept();
    return props.rules.filter((r) => r.enabled || viaScenario.has(r.id) || keep.has(r.id));
  });
  const byId = createMemo(() => new Map(shown().map((r) => [r.id, r])));
  // Keyed by id, so a card keeps its element (and focus) when its rule changes.
  const ids = createMemo(() =>
    shown()
      .slice(0, MAX_CARDS)
      .map((r) => r.id),
  );
  const more = () => Math.max(0, shown().length - MAX_CARDS);
  const toggle = (id: string) => {
    if (byId().get(id)?.enabled) setKept((k) => new Set([...k, id]));
    props.onToggle(id);
  };

  return (
    <section class="mcards" aria-labelledby="mcards-title">
      <h2 class="sr-only" id="mcards-title">
        Modules that are on
      </h2>
      <Show
        when={shown().length > 0}
        fallback={
          <div class="mcards-empty frame">
            <p>Nothing in the Rack is on, so traffic passes untouched.</p>
            <button
              type="button"
              class="btn"
              onClick={() => {
                props.onRack();
              }}
            >
              Open the Rack
            </button>
          </div>
        }
      >
        <For each={ids()}>
          {(id) => (
            <Show when={byId().get(id)}>
              {(rule) => (
                <ModuleCard
                  rule={rule()}
                  fires={props.fires.get(id) ?? 0}
                  viaScenario={!rule().enabled && props.scenarioRules.has(id)}
                  armed={props.armed}
                  online={props.online}
                  fireSource={props.fireSource}
                  onToggle={toggle}
                  onOpen={props.onOpen}
                />
              )}
            </Show>
          )}
        </For>
        <Show when={more() > 0}>
          <button
            type="button"
            class="mcards-more"
            onClick={() => {
              props.onRack();
            }}
          >
            {more()} more {more() === 1 ? "is" : "are"} on in the Rack
          </button>
        </Show>
      </Show>
    </section>
  );
}

function ModuleCard(props: {
  rule: RuleConfig;
  fires: number;
  viaScenario: boolean;
  armed: boolean;
  online: boolean;
  fireSource: FireSource;
  onToggle: (id: string) => void;
  onOpen: (id: string) => void;
}) {
  const id = () => props.rule.id;
  const live = () => props.armed && props.online;
  const state = () => {
    if (!props.online) return { tone: "idle" as const, label: "UNKNOWN", icon: IconLoader };
    if (!props.rule.enabled && !props.viaScenario)
      return { tone: "idle" as const, label: "OFF", icon: IconPower };
    if (!props.armed) return { tone: "idle" as const, label: "SAFE", icon: IconShield };
    if (props.fires === 0) return { tone: "idle" as const, label: "IDLE", icon: IconLoader };
    return breaksRequests(props.rule.module)
      ? { tone: "fail" as const, label: "BREAKING", icon: IconAlertTriangle }
      : { tone: "on" as const, label: "FIRING", icon: IconActivity };
  };
  const odds = () =>
    props.rule.probability >= 100 ? "" : `, ${formatPercent(props.rule.probability)} of requests`;

  return (
    <article class="mcard frame" aria-labelledby={`mc-${id()}`}>
      <div class="mcard-visual">
        <StatusChip
          tone={state().tone}
          label={state().label}
          icon={state().icon}
          class="mcard-chip"
        />
        <MiniSphere
          rule={id()}
          kind={props.rule.module}
          on={props.rule.enabled || props.viaScenario}
          live={live()}
          fires={props.fireSource}
        />
      </div>
      <div class="mcard-info">
        <h3 class="mcard-title" id={`mc-${id()}`}>
          {id()}
        </h3>
        <p class="mcard-what">
          <span class="lbl">{MODULE_NAME[props.rule.module]}</span> {ruleEffect(props.rule)}
          {odds()}
        </p>
        <p class="mcard-where mono">{ruleTarget(props.rule.path, props.rule.method)}</p>
        <p class="mcard-stat">
          <span class="numeral-s">{props.fires}</span>
          <span class="lbl">fires in the last 10 s</span>
        </p>
      </div>
      <div class="mcard-actions">
        <Show
          when={!props.viaScenario}
          fallback={<span class="mcard-via lbl">Turned on by a scenario</span>}
        >
          <button
            type="button"
            class="sw"
            role="switch"
            aria-checked={props.rule.enabled}
            aria-label={`${id()} on`}
            disabled={!props.online}
            onClick={() => {
              props.onToggle(id());
            }}
          />
          <span class="lbl" aria-hidden="true">
            {props.rule.enabled ? "On" : "Off"}
          </span>
        </Show>
        <button
          type="button"
          class="icon-btn"
          onClick={() => {
            props.onOpen(id());
          }}
        >
          <IconAdjustmentsHorizontal size={18} strokeWidth={1.5} aria-hidden="true" />
          <span class="sr-only">Edit {id()} in the Rack</span>
        </button>
      </div>
    </article>
  );
}
