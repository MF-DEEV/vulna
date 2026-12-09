import { IconApi, IconBraces, IconTimelineEvent, IconWifi } from "@tabler/icons-solidjs";
import { createMemo, createSignal, Index, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { Track } from "../bindings/Track";
import {
  cueAt,
  cueList,
  describeBlock,
  formatClock,
  scenarioLength,
  type Cue,
} from "../lib/timeline";
import type { Icon } from "./ui/StatusChip";

/** An icon per track, the same as on the timeline. */
export const TRACK_ICON: Record<Track, Icon> = {
  network: IconWifi,
  api: IconApi,
  data: IconBraces,
};

/**
 * The scenario as a list of moments, each block switching on and off, with
 * the last one the playhead passed marked. Picking one goes there.
 */
export function CueList(props: {
  scenario: ScenarioConfig;
  playhead: number;
  /** The block Vulna refused, if any. */
  invalid: number | null;
  /** Go to a cue's moment and open its block; `seek` is false for one at the very end. */
  onGo: (cue: Cue, seek: boolean) => void;
}) {
  const cues = createMemo(() => cueList(props.scenario));
  const length = createMemo(() => scenarioLength(props.scenario));
  /** The cue picked last and where it put the playhead. */
  const [picked, setPicked] = createSignal<{ index: number; at: number } | null>(null);
  // Several cues can share a moment; the one picked stays marked while the
  // playhead is still where it put it.
  const current = createMemo(() => {
    const passed = cueAt(cues(), props.playhead);
    const p = picked();
    if (p && p.index < cues().length) {
      // Still there, or playing on before the next moment.
      const same = cues()[passed]?.at === cues()[p.index]?.at;
      if (same || Math.abs(props.playhead - p.at) < 250) return p.index;
    }
    return passed;
  });
  /** A block that ends with the scenario has nowhere to seek to. */
  const atEnd = (c: Cue) => c.at >= length();
  return (
    <section class="cues" aria-labelledby="cues-title">
      <h3 class="side-h" id="cues-title">
        <IconTimelineEvent size={20} strokeWidth={1.4} aria-hidden="true" />
        Cues
      </h3>
      <Show
        when={cues().length > 0}
        fallback={<p class="note">Each block's start and end shows up here.</p>}
      >
        {/* By position, so an edit to a block keeps focus on its cue. */}
        <ol class="trace cue-list">
          <Index each={cues()}>
            {(cue, i) => {
              const block = () => props.scenario.block[cue().index];
              const label = () => {
                const b = block();
                return b ? (b.name ?? describeBlock(b)) : "";
              };
              const edge = () => (cue().edge === "start" ? "on" : "off");
              const bad = () => props.invalid === cue().index;
              return (
                <li class="trace-item" classList={{ now: i === current(), fail: bad() }}>
                  <span class="trace-t mono" aria-hidden="true">
                    {formatClock(cue().at)}
                  </span>
                  <button
                    type="button"
                    class="trace-body"
                    aria-current={i === current() ? "step" : undefined}
                    aria-label={`${atEnd(cue()) ? "Open" : "Go to"} ${formatClock(cue().at)}, ${label()} ${edge()}${bad() ? ", not saved" : ""}`}
                    onClick={() => {
                      const c = cue();
                      const seek = !atEnd(c);
                      if (seek) setPicked({ index: i, at: c.at });
                      props.onGo(c, seek);
                    }}
                  >
                    <span class="trace-ico">
                      <Show when={block()}>
                        {(b) => (
                          <Dynamic
                            component={TRACK_ICON[b().track]}
                            size={16}
                            strokeWidth={1.5}
                            aria-hidden="true"
                          />
                        )}
                      </Show>
                    </span>
                    <span class="trace-text">
                      <span class="trace-main">{label()}</span>
                      <span class="trace-detail">
                        {edge()}
                        {bad() ? ", not saved" : ""}
                      </span>
                    </span>
                  </button>
                </li>
              );
            }}
          </Index>
        </ol>
      </Show>
    </section>
  );
}
