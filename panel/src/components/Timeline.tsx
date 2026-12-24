import { IconPlus } from "@tabler/icons-solidjs";
import { createMemo, createSignal, For, Index, onCleanup, onMount, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { Track } from "../bindings/Track";
import {
  describeBlock,
  endOf,
  formatClock,
  moveBlock,
  resizeBlock,
  scenarioLength,
  snapTo,
  ticks,
  TRACKS,
  viewSpan,
} from "../lib/timeline";
import { TRACK_ICON } from "./CueList";

/** Keyboard steps: arrows move by a second, Alt+arrows by a tenth. */
const STEP_MS = 1000;
const FINE_STEP_MS = 100;
/** Blocks narrower than this hide their resize grips; the keyboard still resizes. */
const GRIP_MIN_PX = 40;

type DragMode = "move" | "start" | "end";

interface Drag {
  index: number;
  mode: DragMode;
  pointer: number;
  x0: number;
  y0: number;
  origin: ScenarioConfig;
  span: number;
  moved: boolean;
}

export interface TimelineProps {
  scenario: ScenarioConfig;
  /** Presets and a lost connection: blocks can be picked and read, not changed. */
  readOnly: boolean;
  /** Why it is read-only, for the keyboard user who tries anyway. */
  readOnlyReason: string;
  /** Where the playhead (or the cue, when this scenario isn't loaded) is. */
  playhead: number;
  /** Whether this scenario is the one loaded in the player. */
  loaded: boolean;
  /** Whether the player is moving through it right now. */
  playing: boolean;
  /** Blocks under the playhead while loaded. */
  active: readonly number[];
  selected: number | null;
  /** The block Vulna refused, if any. */
  invalid: number | null;
  onSelect: (index: number) => void;
  /** A change to save; `immediate` for pointer drops, debounced for key nudges. */
  onChange: (next: ScenarioConfig, immediate: boolean) => void;
  onAdd: (track: Track, at: number) => void;
  onRemove: (index: number) => void;
  onSeek: (ms: number) => void;
  announce: (text: string) => void;
}

const trackLabel = (track: Track) => TRACKS.find((t) => t.track === track)?.label ?? track;

/** Tracks, blocks and the playhead, editable with a pointer or the keyboard. */
export function Timeline(props: TimelineProps) {
  const [preview, setPreview] = createSignal<ScenarioConfig | null>(null);
  const [drag, setDrag] = createSignal<Drag | null>(null);
  const [laneWidth, setLaneWidth] = createSignal(600);
  const [confirmRemove, setConfirmRemove] = createSignal<number | null>(null);
  let layer: HTMLDivElement | undefined;
  let ruler: HTMLDivElement | undefined;

  const shown = () => preview() ?? props.scenario;
  // The span stays put during a drag, so the block under the pointer doesn't slide.
  const span = createMemo(() => drag()?.span ?? viewSpan(shown()));
  const length = () => scenarioLength(shown());
  const pct = (ms: number) => `${String((ms / span()) * 100)}%`;
  const tickList = () => ticks(span(), laneWidth() < 420 ? 4 : 8);

  onMount(() => {
    if (!layer) return;
    const observer = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width;
      if (width) setLaneWidth(width);
    });
    observer.observe(layer);
    onCleanup(() => {
      observer.disconnect();
    });
  });

  const msAt = (clientX: number, el: HTMLElement) => {
    const rect = el.getBoundingClientRect();
    return ((clientX - rect.left) / Math.max(rect.width, 1)) * span();
  };
  const trackAt = (clientY: number): Track | null => {
    if (!layer) return null;
    const rect = layer.getBoundingClientRect();
    const row = Math.floor(((clientY - rect.top) / rect.height) * TRACKS.length);
    return TRACKS[row]?.track ?? null;
  };

  const where = (s: ScenarioConfig, index: number) => {
    const b = s.block[index];
    if (!b) return "";
    return `${formatClock(b.start_ms)} to ${formatClock(endOf(b))}, ${trackLabel(b.track)} track`;
  };

  const startDrag = (ev: PointerEvent, index: number, mode: DragMode) => {
    if (ev.button !== 0) return;
    // preventDefault below keeps focus from moving, so commit a field still
    // being typed in (it belongs to the block picked before) by hand.
    const active = document.activeElement;
    if (active instanceof HTMLElement && !active.classList.contains("blk-body")) active.blur();
    props.onSelect(index);
    document.getElementById(`timeline@${String(index)}`)?.focus({ preventScroll: true });
    if (props.readOnly) return;
    ev.preventDefault();
    (ev.currentTarget as HTMLElement).setPointerCapture(ev.pointerId);
    setDrag({
      index,
      mode,
      pointer: ev.pointerId,
      x0: ev.clientX,
      y0: ev.clientY,
      origin: props.scenario,
      span: viewSpan(props.scenario),
      moved: false,
    });
  };
  const moveDrag = (ev: PointerEvent) => {
    const d = drag();
    if (!d || ev.pointerId !== d.pointer || !layer) return;
    const block = d.origin.block[d.index];
    if (!block) return;
    const dx = ev.clientX - d.x0;
    if (!d.moved && Math.abs(dx) < 4 && Math.abs(ev.clientY - d.y0) < 8) return;
    const delta = (dx / Math.max(layer.getBoundingClientRect().width, 1)) * d.span;
    let next: ScenarioConfig | null;
    if (d.mode === "move") {
      next = moveBlock(
        d.origin,
        d.index,
        snapTo(block.start_ms + delta),
        trackAt(ev.clientY) ?? block.track,
      );
    } else {
      const edge = d.mode === "start" ? block.start_ms : endOf(block);
      next = resizeBlock(d.origin, d.index, d.mode, snapTo(edge + delta));
    }
    setDrag({ ...d, moved: true });
    if (next) setPreview(next);
  };
  const endDrag = (ev: PointerEvent, commit: boolean) => {
    const d = drag();
    if (!d || ev.pointerId !== d.pointer) return;
    const next = preview();
    setDrag(null);
    setPreview(null);
    if (commit && d.moved && next && next !== d.origin) {
      props.onChange(next, true);
      props.announce(`Block ${String(d.index + 1)} now runs ${where(next, d.index)}.`);
    }
  };

  const onBlockKey = (ev: KeyboardEvent, index: number) => {
    const s = props.scenario;
    const block = s.block[index];
    if (!block) return;
    if (ev.key === "Escape") {
      if (drag()) {
        setDrag(null);
        setPreview(null);
      }
      setConfirmRemove(null);
      return;
    }
    const arrows = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
    const removing = ev.key === "Delete" || ev.key === "Backspace";
    if (!arrows.includes(ev.key) && !removing) return;
    ev.preventDefault();
    if (props.readOnly) {
      props.announce(props.readOnlyReason);
      return;
    }
    if (removing) {
      if (confirmRemove() === index) {
        setConfirmRemove(null);
        props.onRemove(index);
      } else {
        setConfirmRemove(index);
        props.announce(`Press ${ev.key} again to remove block ${String(index + 1)}.`);
      }
      return;
    }
    setConfirmRemove(null);
    // Alt is a finer step for moves; with Shift it picks the start edge instead.
    const resizing = ev.shiftKey;
    const fine = ev.altKey && !resizing;
    const step = (fine ? FINE_STEP_MS : STEP_MS) * (ev.key === "ArrowLeft" ? -1 : 1);
    let next: ScenarioConfig | null;
    if (ev.key === "ArrowUp" || ev.key === "ArrowDown") {
      const row = TRACKS.findIndex((t) => t.track === block.track);
      const to = TRACKS[row + (ev.key === "ArrowUp" ? -1 : 1)];
      next = to ? moveBlock(s, index, block.start_ms, to.track) : s;
    } else if (resizing && ev.altKey) {
      next = resizeBlock(s, index, "start", block.start_ms + step);
    } else if (resizing) {
      next = resizeBlock(s, index, "end", endOf(block) + step);
    } else {
      next = moveBlock(s, index, block.start_ms + step);
    }
    if (!next || next === s) {
      props.announce(`Block ${String(index + 1)} can't go further that way.`);
      return;
    }
    props.onChange(next, false);
    props.announce(`Block ${String(index + 1)}: ${where(next, index)}.`);
  };

  /** The ruler's value: whole seconds while playing. */
  const heard = () => (props.playing ? Math.floor(props.playhead / 1000) * 1000 : props.playhead);
  const seekTo = (ms: number) => {
    const max = Math.max(length() - 1, 0);
    props.onSeek(Math.round(Math.min(Math.max(ms, 0), max)));
  };
  const [scrubbing, setScrubbing] = createSignal(false);

  return (
    <div
      class="tl frame"
      classList={{ dragging: drag()?.moved === true, ro: props.readOnly, playing: props.playing }}
      style={{ "--tracks": String(TRACKS.length) }}
    >
      <div class="tl-corner lbl" aria-hidden="true">
        Time
      </div>
      <div
        class="tl-ruler"
        ref={ruler}
        role="slider"
        tabIndex={0}
        aria-label={props.loaded ? "Playhead" : "Start position"}
        aria-valuemin={0}
        aria-valuemax={length()}
        aria-valuenow={Math.round(heard())}
        aria-valuetext={`${formatClock(heard())} of ${formatClock(length())}`}
        aria-disabled={length() === 0 ? "true" : undefined}
        onPointerDown={(ev) => {
          if (ev.button !== 0 || length() === 0 || !ruler) return;
          ruler.setPointerCapture(ev.pointerId);
          setScrubbing(true);
          seekTo(snapTo(msAt(ev.clientX, ruler)));
        }}
        onPointerMove={(ev) => {
          if (scrubbing() && ruler) seekTo(snapTo(msAt(ev.clientX, ruler)));
        }}
        onPointerUp={() => setScrubbing(false)}
        onPointerCancel={() => setScrubbing(false)}
        onKeyDown={(ev) => {
          const big = ev.shiftKey ? 10 : 1;
          const moves: Record<string, number> = {
            ArrowLeft: props.playhead - STEP_MS * big,
            ArrowDown: props.playhead - STEP_MS * big,
            ArrowRight: props.playhead + STEP_MS * big,
            ArrowUp: props.playhead + STEP_MS * big,
            PageDown: props.playhead - STEP_MS * 10,
            PageUp: props.playhead + STEP_MS * 10,
            Home: 0,
            End: length(),
          };
          const to = moves[ev.key];
          if (to === undefined || length() === 0) return;
          ev.preventDefault();
          seekTo(to);
        }}
      >
        <For each={tickList()}>
          {(t) => (
            <span class="tl-tick mono" style={{ left: pct(t) }}>
              {formatClock(t)}
            </span>
          )}
        </For>
        <Show when={length() > 0}>
          <span class="tl-end" style={{ left: pct(length()) }} aria-hidden="true" />
        </Show>
        <span
          class="tl-head"
          classList={{ cue: !props.loaded, flip: props.playhead / span() > 0.85 }}
          style={{ left: pct(props.playhead) }}
          aria-hidden="true"
        >
          <span class="tl-tag mono">{formatClock(props.playhead)}</span>
        </span>
      </div>
      <For each={TRACKS}>
        {(t, row) => (
          <div class="tl-track" style={{ "grid-row": String(row() + 2) }}>
            <span class="tl-track-l">
              <Dynamic
                component={TRACK_ICON[t.track]}
                size={16}
                strokeWidth={1.5}
                aria-hidden="true"
              />
              <span class="lbl">{t.label}</span>
            </span>
            <button
              type="button"
              class="tl-add"
              id={`tl-add-${t.track}`}
              disabled={props.readOnly}
              aria-label={`Add a block to the ${t.label} track`}
              onClick={() => {
                props.onAdd(t.track, props.playhead);
              }}
            >
              <IconPlus size={16} strokeWidth={1.6} aria-hidden="true" />
            </button>
          </div>
        )}
      </For>
      <div
        class="tl-layer"
        ref={layer}
        role="group"
        aria-label="Blocks"
        aria-describedby="tl-keys"
        onDblClick={(ev) => {
          if (props.readOnly || ev.target !== layer) return;
          const track = trackAt(ev.clientY);
          if (track) props.onAdd(track, snapTo(msAt(ev.clientX, layer)));
        }}
      >
        <For each={TRACKS}>
          {(_, row) => (
            <div class="tl-lane" style={{ top: `calc(${String(row())} * var(--row))` }} />
          )}
        </For>
        <Show when={length() > 0}>
          <span class="tl-end" style={{ left: pct(length()) }} aria-hidden="true" />
        </Show>
        <Show when={shown().block.length === 0}>
          <p class="tl-empty">
            Nothing here yet. Add a block with + next to a track
            {props.readOnly ? "" : ", or double-click a track"}.
          </p>
        </Show>
        {/* By index, so a block keeps its element (and focus) when it changes track. */}
        <Index each={shown().block}>
          {(block, index) => {
            const row = () => TRACKS.findIndex((t) => t.track === block().track);
            const px = () => (block().duration_ms / span()) * laneWidth();
            const live = () => props.loaded && props.active.includes(index);
            return (
              <div
                class="blk"
                classList={{
                  sel: props.selected === index,
                  live: live(),
                  bad: props.invalid === index,
                  held: drag()?.index === index && drag()?.moved === true,
                }}
                style={{
                  left: pct(block().start_ms),
                  width: pct(block().duration_ms),
                  top: `calc(${String(row())} * var(--row))`,
                }}
              >
                <button
                  type="button"
                  class="blk-body"
                  id={`timeline@${String(index)}`}
                  aria-current={props.selected === index ? "true" : undefined}
                  aria-label={`Block ${String(index + 1)}${block().name ? `, ${block().name ?? ""}` : ""}: ${describeBlock(block())}, ${where(shown(), index)}${live() ? ", on now" : ""}${props.invalid === index ? ", not saved" : ""}`}
                  onPointerDown={(ev) => {
                    startDrag(ev, index, "move");
                  }}
                  onPointerMove={moveDrag}
                  onPointerUp={(ev) => {
                    endDrag(ev, true);
                  }}
                  onPointerCancel={(ev) => {
                    endDrag(ev, false);
                  }}
                  onClick={() => {
                    props.onSelect(index);
                  }}
                  onKeyDown={(ev) => {
                    onBlockKey(ev, index);
                  }}
                  onBlur={() => {
                    if (confirmRemove() === index) setConfirmRemove(null);
                  }}
                >
                  <span class="blk-tag mono">{describeBlock(block())}</span>
                  <Show when={block().name}>
                    <span class="blk-name">{block().name}</span>
                  </Show>
                  <Show when={props.invalid === index || live()}>
                    <span class="blk-state mono" aria-hidden="true">
                      {props.invalid === index ? "not saved" : "on"}
                    </span>
                  </Show>
                </button>
                <Show when={!props.readOnly && px() >= GRIP_MIN_PX}>
                  <span
                    class="blk-grip start"
                    aria-hidden="true"
                    onPointerDown={(ev) => {
                      startDrag(ev, index, "start");
                    }}
                    onPointerMove={moveDrag}
                    onPointerUp={(ev) => {
                      endDrag(ev, true);
                    }}
                    onPointerCancel={(ev) => {
                      endDrag(ev, false);
                    }}
                  />
                  <span
                    class="blk-grip end"
                    aria-hidden="true"
                    onPointerDown={(ev) => {
                      startDrag(ev, index, "end");
                    }}
                    onPointerMove={moveDrag}
                    onPointerUp={(ev) => {
                      endDrag(ev, true);
                    }}
                    onPointerCancel={(ev) => {
                      endDrag(ev, false);
                    }}
                  />
                </Show>
              </div>
            );
          }}
        </Index>
        <span
          class="tl-head"
          classList={{ cue: !props.loaded }}
          style={{ left: pct(props.playhead) }}
          aria-hidden="true"
        />
      </div>
      <p class="hint tl-keys" id="tl-keys">
        {props.readOnly
          ? "Pick a block to see what it does."
          : "Drag a block to move it, or its edges to resize it. With the keyboard: arrows move a block by a second (Alt: a tenth), Shift with arrows moves its end and Shift+Alt its start, up and down change its track, Delete twice removes it."}
      </p>
    </div>
  );
}
