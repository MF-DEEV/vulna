import { For, Show } from "solid-js";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { scenarioLength, TRACKS } from "../lib/timeline";

/**
 * A scenario's tracks at a glance, one thin lane each with its blocks, and the
 * playhead while it plays. Decorative: the list item says the length and the
 * number of blocks.
 */
export function ScenarioMap(props: { scenario: ScenarioConfig; playhead: number | null }) {
  const span = () => Math.max(scenarioLength(props.scenario), 1);
  const pct = (ms: number) => `${String(Math.min(100, (ms / span()) * 100))}%`;
  return (
    <span class="sc-map" aria-hidden="true">
      <For each={TRACKS}>
        {(t) => (
          <span class="sc-map-lane">
            <For each={props.scenario.block.filter((b) => b.track === t.track)}>
              {(b) => <i style={{ left: pct(b.start_ms), width: pct(b.duration_ms) }} />}
            </For>
          </span>
        )}
      </For>
      <Show when={props.playhead !== null}>
        <span class="sc-map-head" style={{ left: pct(props.playhead ?? 0) }} />
      </Show>
    </span>
  );
}
