import {
  IconActivity,
  IconCopy,
  IconDownload,
  IconFileImport,
  IconLock,
  IconPlayerPause,
  IconPlus,
} from "@tabler/icons-solidjs";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import type { Playback } from "../bindings/Playback";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import type { ImportResult } from "../bindings/ImportResult";
import { api, exportUrl } from "../lib/api";
import type { EventFeed } from "../lib/feed";
import { focusById, onRequest, OPEN_SCENARIO } from "../lib/focus";
import type { Scenarios } from "../lib/scenarios";
import {
  addBlock,
  aheadOf,
  formatClock,
  isPreset,
  MAX_SCENARIO_MS,
  type PendingSeek,
  playheadAt,
  removeBlock,
  scenarioEnd,
  scenarioLabel,
  scenarioLength,
} from "../lib/timeline";
import { BlockInspector } from "./BlockInspector";
import { CueList } from "./CueList";
import type { FireSource } from "./MiniSphere";
import { ImportScenario } from "./ImportScenario";
import { SavedTo } from "./SavedTo";
import { ScenarioMap } from "./ScenarioMap";
import { ScenarioPlayer } from "./ScenarioPlayer";
import { Timeline } from "./Timeline";
import { TimeField } from "./TimeField";
import { WholeNumberField } from "./WholeNumberField";
import { FileTile } from "./ui/FileTile";
import { StatusChip } from "./ui/StatusChip";

const ID_PATTERN = /^[A-Za-z0-9_.:-]{1,64}$/;

/** The Scenarios screen: the list on the side, the selected scenario's timeline and player. */
export function ScenariosView(props: {
  scenarios: Scenarios;
  presets: readonly ScenarioConfig[];
  rules: readonly RuleConfig[];
  playback: Playback | null;
  /** `performance.now()` when `playback` arrived. */
  playbackAt: number;
  online: boolean;
  armed: boolean;
  savePath: string | null;
  /** Whether the screen is showing, so the playhead only animates then. */
  visible: boolean;
  reducedMotion: boolean;
  /** Hands out a way to open the import dialog, for ⌘K. */
  bindImport: (open: () => void) => void;
  /** New events, for the player's waveform. */
  feed: EventFeed;
  /** Fires in the last 10 s, by rule and by `scenarioKey`. */
  fires: ReadonlyMap<string, number>;
  fireSource: FireSource;
}) {
  const all = () => [...props.scenarios.list(), ...props.presets];
  const [selectedId, setSelectedId] = createSignal<string | null>(null);
  const [selectedBlock, setSelectedBlock] = createSignal<number | null>(null);
  const [cue, setCue] = createSignal(0);
  const [presetLoop, setPresetLoop] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [playError, setPlayError] = createSignal<string | null>(null);
  const [now, setNow] = createSignal(performance.now());
  const [confirmDelete, setConfirmDelete] = createSignal(false);

  /**
   * A scenario this panel just created, copied or renamed. Vulna's echo and
   * the HTTP answer can come in either order, so until the id shows up the
   * editor keeps showing `from` (the old id of a rename), and nothing else
   * gets picked in the meantime.
   */
  const [pending, setPending] = createSignal<{ to: string; from: string | null } | null>(null);
  createEffect(() => {
    const p = pending();
    if (p && all().some((s) => s.id === p.to)) setPending(null);
  });

  // Pick something to show: the playing scenario, else the first one. The
  // presets can arrive before Vulna's first message, which brings the user's
  // own scenarios and what is playing, so wait for that.
  createEffect(() => {
    if (!props.playback) return;
    const id = selectedId();
    if (pending() || (id && all().some((s) => s.id === id))) return;
    const playing = props.playback.scenario;
    setSelectedId(playing ?? all()[0]?.id ?? null);
    setSelectedBlock(null);
  });

  const scenario = createMemo(() => {
    const found = all().find((s) => s.id === selectedId());
    const from = pending()?.from;
    return found ?? (from ? (all().find((s) => s.id === from) ?? null) : null);
  });

  /**
   * The picked block as it was last seen, so a change from another panel
   * (a block removed before it, say) doesn't silently move the pick.
   */
  let pickedBlock: string | null = null;
  const pick = (index: number | null) => {
    setSelectedBlock(index);
    const block = index === null ? undefined : scenario()?.block[index];
    pickedBlock = block ? JSON.stringify(block) : null;
  };
  createEffect(
    on(scenario, (s) => {
      const index = selectedBlock();
      if (!s || index === null || pickedBlock === null) return;
      if (JSON.stringify(s.block[index]) === pickedBlock) return;
      const moved = s.block.findIndex((b) => JSON.stringify(b) === pickedBlock);
      setSelectedBlock(moved >= 0 ? moved : null);
      if (moved < 0) pickedBlock = null;
    }),
  );
  const preset = () => {
    const s = scenario();
    return s ? isPreset(s) : false;
  };
  const readOnly = () => preset() || !props.online;
  const loaded = () => {
    const p = props.playback;
    return p !== null && p.scenario !== null && p.scenario === selectedId();
  };
  const state = () => (loaded() ? (props.playback?.state ?? "stopped") : "stopped");
  const error = () => {
    const id = selectedId();
    return id ? (props.scenarios.errorFor(id) ?? null) : null;
  };

  // The playhead moves between messages: once a frame, or four times a
  // second with reduced motion.
  createEffect(() => {
    if (!props.visible || props.playback?.state !== "playing") return;
    let frame = 0;
    let timer: ReturnType<typeof setInterval> | undefined;
    if (props.reducedMotion) {
      timer = setInterval(() => setNow(performance.now()), 250);
    } else {
      const tick = () => {
        setNow(performance.now());
        frame = requestAnimationFrame(tick);
      };
      frame = requestAnimationFrame(tick);
    }
    onCleanup(() => {
      cancelAnimationFrame(frame);
      clearInterval(timer);
    });
  });
  /**
   * A seek on its way to Vulna: the playhead shows it right away, so arrow
   * keys pressed in a row each move on from the last one. `taken` is Vulna's
   * time of the seek once it answered: a message from before that was already
   * on its way and doesn't move the playhead back.
   */
  const [seeking, setSeeking] = createSignal<PendingSeek | null>(null);
  const playhead = () => {
    const p = props.playback;
    if (!loaded() || !p) return cue();
    const sent = seeking();
    if (sent && aheadOf(sent, p)) {
      const moved = p.state === "playing" ? now() - sent.at : 0;
      const at = sent.ms + Math.max(moved, 0);
      return p.loop && p.length_ms > 0 ? at % p.length_ms : Math.min(at, p.length_ms);
    }
    return playheadAt(p, props.playbackAt, now());
  };

  // Keep the cue inside the scenario when it gets shorter.
  createEffect(
    on(scenario, (s) => {
      if (s && cue() >= scenarioLength(s)) setCue(0);
    }),
  );

  const edit = (next: ScenarioConfig, immediate: boolean) => {
    const id = selectedId();
    if (!id || preset()) return;
    const index = selectedBlock();
    const block = index === null ? undefined : next.block[index];
    if (block) pickedBlock = JSON.stringify(block);
    props.scenarios.edit(id, () => next, immediate);
  };

  const play = async () => {
    const s = scenario();
    if (!s) return;
    setPlayError(null);
    const result =
      loaded() && state() === "paused"
        ? await api.resume()
        : loaded() && state() === "playing"
          ? await api.pause()
          : await api.start({
              scenario: s.id,
              at_ms: Math.min(cue(), Math.max(scenarioLength(s) - 1, 0)),
              ...(preset() ? { loop: presetLoop() } : {}),
            });
    if (!result.ok) setPlayError(result.message);
  };
  const stop = async () => {
    setPlayError(null);
    const stopButton = document.activeElement;
    const result = await api.stop();
    if (!result.ok) setPlayError(result.message);
    // The button disables itself once stopped, which drops focus.
    else if (stopButton?.id === "tp-stop") focusById("tp-play");
  };
  const seek = (ms: number) => {
    if (!loaded()) {
      setCue(ms);
      return;
    }
    const sent = { ms, at: performance.now(), taken: null };
    setSeeking(sent);
    void api.seek(ms).then((r) => {
      if (r.ok) {
        // Unless another seek went out since.
        setSeeking((s) => (s === sent ? { ...sent, taken: r.value.at_ms } : s));
      } else {
        setSeeking((s) => (s === sent ? null : s));
        setPlayError(r.message);
      }
    });
  };
  const looping = () => {
    const s = scenario();
    if (loaded()) return props.playback?.loop ?? false;
    return preset() ? presetLoop() : (s?.loop ?? false);
  };
  const toggleLoop = () => {
    const s = scenario();
    if (!s) return;
    const next = !looping();
    if (preset()) {
      setPresetLoop(next);
      if (loaded())
        void api.setLoop(next).then((r) => {
          if (!r.ok) setPlayError(r.message);
        });
      return;
    }
    // A user scenario keeps its loop in vulna.toml, and the player follows the
    // edit. The run may have its own setting from a start, so set that too.
    edit({ ...s, loop: next }, true);
    if (loaded())
      void api.setLoop(next).then((r) => {
        if (!r.ok) setPlayError(r.message);
      });
  };

  const add = (track: Parameters<typeof addBlock>[1], at: number) => {
    const s = scenario();
    if (!s || readOnly()) return;
    const added = addBlock(s, track, at);
    if (!added) {
      setMessage("That track has no room left.");
      return;
    }
    edit(added.scenario, true);
    pick(null);
    setSelectedBlock(added.index);
    pickedBlock = JSON.stringify(added.scenario.block[added.index]);
    setMessage(`Added block ${String(added.index + 1)}.`);
    focusById(`timeline@${String(added.index)}`);
  };
  const remove = (index: number) => {
    const s = scenario();
    if (!s) return;
    edit(removeBlock(s, index), true);
    setSelectedBlock(null);
    setMessage(`Removed block ${String(index + 1)}.`);
    const rest = s.block.length - 1;
    if (rest > 0) focusById(`timeline@${String(Math.min(index, rest - 1))}`);
    else focusById("tl-add-network");
  };

  onMount(() => {
    onCleanup(
      onRequest(OPEN_SCENARIO, (detail) => {
        if (typeof detail === "string") select(detail);
      }),
    );
  });
  const select = (id: string) => {
    setSelectedId(id);
    setSelectedBlock(null);
    setCue(0);
    setImportNote(null);
    setPresetLoop(false);
    setIdError(null);
    setPlayError(null);
    setConfirmDelete(false);
  };
  const create = async () => {
    const id = await props.scenarios.create();
    if (id) {
      // Pending first, so the selection effect waits for the echo.
      if (!all().some((s) => s.id === id)) setPending({ to: id, from: null });
      select(id);
      focusById("sc-title");
    }
  };
  const copy = async () => {
    const s = scenario();
    if (!s) return;
    const id = await props.scenarios.copy(s);
    if (id) {
      // Pending first, so the selection effect waits for the echo.
      if (!all().some((s) => s.id === id)) setPending({ to: id, from: null });
      select(id);
      focusById("sc-title");
    }
  };
  let openImport: () => void = () => undefined;
  const [importNote, setImportNote] = createSignal<string | null>(null);
  const imported = (result: ImportResult) => {
    const id = result.scenario.id;
    // Pending first, so the selection effect waits for the echo.
    if (!all().some((s) => s.id === id)) setPending({ to: id, from: null });
    select(id);
    const added = result.added_rules.length;
    const parts = [
      result.unchanged
        ? `${scenarioLabel(result.scenario)} (${id}) is already here, unchanged.`
        : `Imported ${scenarioLabel(result.scenario)} as ${id}.`,
      added > 0
        ? `Added ${String(added)} Rack rule${added === 1 ? "" : "s"}, switched off: ${result.added_rules.map((r) => r.id).join(", ")}.`
        : "",
      result.reused_rules.length > 0
        ? `Reused ${result.reused_rules.join(", ")} from the Rack.`
        : "",
      result.skipped_rules.length > 0
        ? `Left out ${result.skipped_rules.join(", ")}, which it doesn't use.`
        : "",
    ];
    setImportNote(parts.filter(Boolean).join(" "));
    focusById("sc-title");
  };
  /** Vulna exports what it saved, so not while a rename is on its way. */
  const canExport = () => props.online && pending() === null;
  /** An edit that isn't saved yet goes out first, so the file has it. */
  const exportSaved = (ev: MouseEvent & { currentTarget: HTMLAnchorElement }) => {
    const id = selectedId();
    if (!id || !props.scenarios.pending(id)) return;
    ev.preventDefault();
    const link = ev.currentTarget;
    void props.scenarios.flush(id).then(() => {
      // Refused: the error says so, and the file would be missing the edit.
      if (!props.scenarios.errorFor(id)) link.click();
    });
  };
  const deleteScenario = async () => {
    const id = selectedId();
    if (!id) return;
    if (await props.scenarios.remove(id)) {
      setSelectedId(null);
      focusById("sc-new");
    }
  };
  const rename = async (input: HTMLInputElement) => {
    const id = selectedId();
    const next = input.value.trim();
    if (!id || next === id) return;
    if (!ID_PATTERN.test(next) || next.startsWith("preset:")) {
      input.value = id;
      setMessage("");
      setIdError(
        "An id uses letters, digits, -, _, . and : (up to 64), and can't start with preset:.",
      );
      return;
    }
    setIdError(null);
    if (pending()) return;
    setPending({ to: next, from: id });
    setSelectedId(next);
    if (!(await props.scenarios.rename(id, next))) {
      setPending(null);
      setSelectedId(id);
      input.value = id;
    }
  };
  const [idError, setIdError] = createSignal<string | null>(null);

  const settingError = (field: string) => {
    const e = error();
    return e && e.block === null && e.field === field ? e.message : null;
  };
  /** Settings errors open the settings, so they aren't hidden in a closed section. */
  const settingsRefused = () =>
    ["name", "id", "length_ms", "seed", "description"].some((f) => settingError(f) !== null) ||
    idError() !== null;
  const generalError = () => {
    const e = error();
    if (!e) return null;
    const placed =
      (e.block !== null && e.block === selectedBlock()) ||
      (e.block === null &&
        ["name", "id", "length_ms", "seed", "description"].includes(e.field ?? ""));
    return placed ? null : e.message;
  };

  /** One list item, keyed by id: an update from Vulna keeps its element and focus. */
  const item = (id: string, from: () => readonly ScenarioConfig[]) => (
    <Show when={from().find((x) => x.id === id)}>{(s) => itemFor(s)}</Show>
  );
  const itemFor = (scenario: () => ScenarioConfig) => {
    const s = {
      get id() {
        return scenario().id;
      },
      get block() {
        return scenario().block;
      },
    };
    const playing = () =>
      props.playback?.scenario === s.id && props.playback.state !== "stopped"
        ? props.playback.state
        : null;
    /** Where the player is in this scenario, while it is the one loaded. */
    const head = () => {
      const p = props.playback;
      if (!playing() || !p) return null;
      return s.id === selectedId() ? playhead() : playheadAt(p, props.playbackAt, now());
    };
    return (
      <li>
        <button
          type="button"
          class="sc-item"
          data-tour={`scenario-${s.id}`}
          classList={{ live: playing() === "playing" }}
          aria-current={selectedId() === s.id ? "true" : undefined}
          onClick={() => {
            select(s.id);
          }}
        >
          <span class="sc-item-top">
            <span class="sc-item-name">{scenarioLabel(scenario())}</span>
            <Show when={playing()}>
              {(p) => (
                <StatusChip
                  class="sc-item-chip"
                  tone={p() === "playing" ? "on" : "idle"}
                  label={p() === "playing" ? "PLAYING" : "PAUSED"}
                  icon={p() === "playing" ? IconActivity : IconPlayerPause}
                />
              )}
            </Show>
          </span>
          <ScenarioMap scenario={scenario()} playhead={head()} />
          <span class="mono sc-item-meta">
            {formatClock(scenarioLength(scenario()))}, {String(s.block.length)}{" "}
            {s.block.length === 1 ? "block" : "blocks"}
          </span>
        </button>
      </li>
    );
  };

  // Equal while the same block stays picked, so an edit doesn't rebuild the
  // inspector (and drop focus from the control being used).
  const inspected = createMemo(
    () => {
      const index = selectedBlock();
      return index !== null && index < (scenario()?.block.length ?? 0) ? { index } : null;
    },
    undefined,
    { equals: (a, b) => a?.index === b?.index },
  );

  /** The scenario in the player, for the header. */
  const nowPlaying = () => {
    const p = props.playback;
    if (!p?.scenario || p.state === "stopped") return null;
    const found = all().find((x) => x.id === p.scenario);
    return { state: p.state, label: found ? scenarioLabel(found) : p.scenario };
  };
  const otherPlaying = () => {
    const p = props.playback;
    if (!p?.scenario || p.scenario === selectedId() || p.state === "stopped") return null;
    return all().find((s) => s.id === p.scenario) ?? null;
  };

  return (
    <section class="sc-view" aria-labelledby="scenarios-title">
      <div class="rack-head">
        <div class="rack-intro">
          <h1 id="scenarios-title" class="view-title" tabIndex={-1}>
            Scenarios
          </h1>
          <p>
            A scenario switches disturbances on and off over time, so you can replay a bad commute
            or a bad deploy. Edits apply while it plays
            <SavedTo path={props.savePath} />.
          </p>
        </div>
        <div class="rack-chips" aria-hidden="true">
          <Show when={nowPlaying()}>
            {(p) => (
              <StatusChip
                tone={p().state === "playing" ? "on" : "idle"}
                label={`${p().state === "playing" ? "PLAYING" : "PAUSED"} ${p().label}`}
                icon={p().state === "playing" ? IconActivity : IconPlayerPause}
                class="sc-now-chip"
              />
            )}
          </Show>
          <StatusChip
            tone="idle"
            label={`${String(props.scenarios.list().length)} YOURS`}
            icon={IconFileImport}
          />
          <StatusChip
            tone="idle"
            label={`${String(props.presets.length)} PRESETS`}
            icon={IconLock}
          />
        </div>
      </div>
      <div class="sc-split">
        <nav class="sc-list" aria-label="Scenarios">
          <h2 class="lbl sc-list-h">
            Yours <span class="sc-n">{props.scenarios.list().length}</span>
          </h2>
          <ul>
            <For each={props.scenarios.list().map((x) => x.id)}>
              {(id) => item(id, props.scenarios.list)}
            </For>
          </ul>
          <Show when={props.scenarios.list().length === 0}>
            <p class="note">None yet. Start one, or copy a preset.</p>
          </Show>
          <button
            type="button"
            class="btn sc-new"
            id="sc-new"
            disabled={!props.online}
            onClick={() => void create()}
          >
            <IconPlus size={16} strokeWidth={1.6} aria-hidden="true" />
            New scenario
          </button>
          <button
            type="button"
            class="btn ghost sc-new"
            id="sc-import"
            disabled={!props.online}
            onClick={() => {
              openImport();
            }}
          >
            <IconFileImport size={16} strokeWidth={1.6} aria-hidden="true" />
            Import a file
          </button>
          <ImportScenario
            online={props.online}
            bindOpen={(open) => {
              openImport = open;
              props.bindImport(open);
            }}
            onImported={imported}
          />
          <Show when={props.scenarios.createError()}>
            {(m) => (
              <p class="field-error" role="alert">
                {m()}
              </p>
            )}
          </Show>
          <h2 class="lbl sc-list-h">
            Presets <span class="sc-n">{props.presets.length}</span>
          </h2>
          <ul>
            <For each={props.presets.map((x) => x.id)}>{(id) => item(id, () => props.presets)}</For>
          </ul>
        </nav>

        <Show
          when={scenario()}
          fallback={<p class="empty sc-empty">Pick a scenario or start a new one.</p>}
        >
          {(s) => (
            <div class="sc-editor">
              <header class="sc-h">
                <div>
                  <div class="sc-id-row">
                    <span class="mono sc-id">{s().id}</span>
                    <Show when={preset()}>
                      <StatusChip tone="idle" label="PRESET, READ-ONLY" icon={IconLock} />
                    </Show>
                  </div>
                  <h2 class="disp" id="sc-title" tabIndex={-1}>
                    {scenarioLabel(s())}
                  </h2>
                  <Show when={s().description}>
                    <p class="sc-desc">{s().description}</p>
                  </Show>
                </div>
                <div class="sc-actions">
                  <a
                    class="xfile"
                    href={canExport() ? exportUrl(s().id, "toml") : undefined}
                    aria-disabled={canExport() ? undefined : "true"}
                    download=""
                    onClick={exportSaved}
                    title="The scenario and the Rack rules it uses, as vulna.toml tables"
                  >
                    <FileTile kind="TOML" />
                    <span>
                      <span class="sr-only">Export </span>TOML
                    </span>
                    <IconDownload size={16} strokeWidth={1.5} aria-hidden="true" />
                  </a>
                  <a
                    class="xfile"
                    href={canExport() ? exportUrl(s().id, "json") : undefined}
                    aria-disabled={canExport() ? undefined : "true"}
                    download=""
                    onClick={exportSaved}
                    title="The same, as JSON for the control API"
                  >
                    <FileTile kind="JSON" />
                    <span>
                      <span class="sr-only">Export </span>JSON
                    </span>
                    <IconDownload size={16} strokeWidth={1.5} aria-hidden="true" />
                  </a>
                  <span class="sc-actions-sep" aria-hidden="true" />
                  <Show
                    when={!preset()}
                    fallback={
                      <button
                        type="button"
                        class="btn accent"
                        disabled={!props.online}
                        onClick={() => void copy()}
                      >
                        <IconCopy size={16} strokeWidth={1.6} aria-hidden="true" />
                        Save a copy to edit
                      </button>
                    }
                  >
                    <span class="mod-state mono" aria-live="polite">
                      {props.scenarios.pending(s().id) ? "saving…" : ""}
                    </span>
                    <button
                      type="button"
                      class="btn ghost"
                      disabled={!props.online}
                      onClick={() => void copy()}
                    >
                      <IconCopy size={16} strokeWidth={1.6} aria-hidden="true" />
                      Duplicate
                    </button>
                    <button
                      type="button"
                      class="remove mono"
                      classList={{ confirm: confirmDelete() }}
                      disabled={!props.online}
                      onClick={() => {
                        if (!confirmDelete()) {
                          setConfirmDelete(true);
                          return;
                        }
                        setConfirmDelete(false);
                        void deleteScenario();
                      }}
                      onBlur={() => setConfirmDelete(false)}
                      onKeyDown={(ev) => {
                        if (ev.key === "Escape") setConfirmDelete(false);
                      }}
                    >
                      {confirmDelete() ? "Confirm delete" : "Delete"}
                      <span class="sr-only"> {scenarioLabel(s())}</span>
                    </button>
                  </Show>
                </div>
              </header>

              <div class="sc-stage">
                <ScenarioPlayer
                  scenario={s()}
                  state={state()}
                  loaded={loaded()}
                  playhead={playhead()}
                  active={props.playback?.active ?? []}
                  iteration={props.playback?.iteration ?? 0}
                  pausedAt={props.playback?.position_ms ?? 0}
                  looping={looping()}
                  online={props.online}
                  armed={props.armed}
                  fires={props.fires}
                  fireSource={props.fireSource}
                  feed={props.feed}
                  onPlay={() => void play()}
                  onStop={() => void stop()}
                  onToggleLoop={toggleLoop}
                />
                <div class="sc-side">
                  <CueList
                    scenario={s()}
                    playhead={playhead()}
                    invalid={error()?.block ?? null}
                    onGo={(c, moves) => {
                      if (moves) seek(c.at);
                      pick(c.index);
                    }}
                  />
                </div>
              </div>
              <p class="hint" id="tp-note">
                {scenarioLength(s()) === 0
                  ? "Nothing to play yet: add a block."
                  : props.armed
                    ? "Play starts from the marker on the ruler. SAFE pauses it."
                    : "Play starts from the marker on the ruler and arms Vulna. SAFE pauses it."}
              </p>
              <Show when={importNote()}>
                {(note) => (
                  <p class="note" role="status">
                    {note()}
                  </p>
                )}
              </Show>
              <Show when={otherPlaying()}>
                {(other) => (
                  <p class="note">
                    {scenarioLabel(other())} is playing. Play here to switch to this one.
                  </p>
                )}
              </Show>
              <Show when={playError()}>
                {(m) => (
                  <p class="field-error" role="alert">
                    {m()}
                  </p>
                )}
              </Show>
              <Show when={generalError()}>
                {(m) => (
                  <p class="field-error" role="alert">
                    {m()}
                  </p>
                )}
              </Show>

              <Timeline
                scenario={s()}
                readOnly={readOnly()}
                readOnlyReason={
                  preset()
                    ? "Presets can't be changed. Save a copy to edit it."
                    : "Vulna is not reachable, so changes can't be saved."
                }
                playhead={playhead()}
                loaded={loaded()}
                playing={state() === "playing"}
                active={props.playback?.active ?? []}
                selected={selectedBlock()}
                invalid={error()?.block ?? null}
                onSelect={pick}
                onChange={edit}
                onAdd={add}
                onRemove={remove}
                onSeek={seek}
                announce={setMessage}
              />
              <p class="sr-only" role="status" aria-live="polite">
                {message()}
              </p>

              {/* Keyed by block, so each block's controls start from their own ranges. */}
              <Show when={inspected()} keyed>
                {(picked) => (
                  <BlockInspector
                    scenario={s()}
                    index={picked.index}
                    readOnly={readOnly()}
                    rules={props.rules}
                    error={error()}
                    onChange={edit}
                    onRemove={() => {
                      remove(picked.index);
                    }}
                  />
                )}
              </Show>

              <Show when={!preset()}>
                <details class="more-d sc-settings" open={settingsRefused()}>
                  <summary>Scenario settings</summary>
                  <div class="mod-patch">
                    <label class="lbl" for="sc-name">
                      Name
                    </label>
                    <input
                      id="sc-name"
                      class="mono"
                      value={s().name ?? ""}
                      placeholder={s().id}
                      maxLength={80}
                      autocomplete="off"
                      disabled={readOnly()}
                      aria-describedby={settingError("name") ? "sc-name-error" : undefined}
                      onChange={(ev) => {
                        const name = ev.currentTarget.value.trim();
                        const next = { ...s() };
                        if (name) next.name = name;
                        else delete next.name;
                        edit(next, true);
                      }}
                    />
                    <Note id="sc-name-error" message={settingError("name")} />
                    <label class="lbl" for="sc-id">
                      Id
                    </label>
                    <input
                      id="sc-id"
                      class="mono"
                      value={s().id}
                      autocomplete="off"
                      spellcheck={false}
                      disabled={readOnly()}
                      aria-describedby={
                        idError() || settingError("id") ? "sc-id-hint sc-id-error" : "sc-id-hint"
                      }
                      aria-invalid={idError() || settingError("id") ? "true" : undefined}
                      onChange={(ev) => void rename(ev.currentTarget)}
                    />
                    <p class="hint" id="sc-id-hint">
                      How vulna.toml and the API name it. It plays on when renamed.
                    </p>
                    <Note id="sc-id-error" message={idError() ?? settingError("id")} />
                    <label class="lbl" for="sc-desc">
                      About
                    </label>
                    <textarea
                      id="sc-desc"
                      aria-describedby={settingError("description") ? "sc-desc-error" : undefined}
                      class="mono"
                      rows={2}
                      maxLength={500}
                      value={s().description ?? ""}
                      placeholder="optional"
                      disabled={readOnly()}
                      onChange={(ev) => {
                        const description = ev.currentTarget.value.trim();
                        const next = { ...s() };
                        if (description) next.description = description;
                        else delete next.description;
                        edit(next, true);
                      }}
                    />
                    <Note id="sc-desc-error" message={settingError("description")} />
                    <TimeField
                      id="sc-length"
                      owner={s().id}
                      label="Length"
                      name="Scenario length, in seconds"
                      placeholder={`${String(scenarioEnd(s()) / 1000)} (the last block's end)`}
                      hint="Leave it empty to end with the last block. A longer one adds a quiet stretch."
                      optional
                      value={s().length_ms}
                      min={Math.max(scenarioEnd(s()), 1)}
                      max={MAX_SCENARIO_MS}
                      disabled={readOnly()}
                      serverError={settingError("length_ms") ? "sc-length-error" : undefined}
                      onCommit={(ms) => {
                        const next = { ...s() };
                        if (ms === undefined) delete next.length_ms;
                        else next.length_ms = ms;
                        edit(next, true);
                      }}
                    />
                    <Note id="sc-length-error" message={settingError("length_ms")} />
                    <WholeNumberField
                      id="sc-seed"
                      owner={s().id}
                      label="Seed"
                      name="Scenario seed"
                      placeholder="global seed"
                      hint="A seed makes each pass roll the same way."
                      noun="A seed"
                      max={Number.MAX_SAFE_INTEGER}
                      value={s().seed}
                      disabled={readOnly()}
                      serverError={settingError("seed") ? "sc-seed-error" : undefined}
                      onCommit={(seed) => {
                        const next = { ...s() };
                        if (seed === undefined) delete next.seed;
                        else next.seed = seed;
                        edit(next, true);
                      }}
                    />
                    <Note id="sc-seed-error" message={settingError("seed")} />
                  </div>
                </details>
              </Show>
            </div>
          )}
        </Show>
      </div>
    </section>
  );
}

function Note(props: { id: string; message: string | null }) {
  return (
    <Show when={props.message}>
      {(message) => (
        <p class="field-error" role="alert" id={props.id}>
          {message()}
        </p>
      )}
    </Show>
  );
}
