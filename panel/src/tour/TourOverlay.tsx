/**
 * The first-run tour: a spotlight on a real control, a card that says what it
 * does, and a cursor that can do it for you ("Show me") or wait while you do
 * ("I'll do it").
 *
 * Nothing here is modal. The overlay lets every click through to the panel,
 * so the cursor's clicks and the viewer's own land on the real controls, and
 * the card is a non-modal dialog that takes focus on each step.
 */
import { IconArrowBackUp, IconCheck, IconPointer, IconX } from "@tabler/icons-solidjs";
import { animate } from "motion/mini";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
  untrack,
  type Accessor,
} from "solid-js";
import type { RuleConfig } from "../bindings/RuleConfig";
import type { Status } from "../bindings/Status";
import { api } from "../lib/api";
import { reducedMotion } from "../lib/motion";
import { seconds } from "../lib/tokens";
import { aimAt, moved, placeCard, spotlight, type Point, type Rect, type Side } from "./geometry";
import { GhostCursor, type CursorControl } from "./GhostCursor";
import { CiTerminal, ConnectTabs, Finale, FlowDiagram } from "./illustrations";
import { OFF, reduce, watching, type TourEvent, type TourState } from "./machine";
import { autoStart, loadSaved, save, type Before } from "./persist";
import { bodyOf, CHAPTERS, stepsFor, type Call, type Step, type TourSnapshot } from "./steps";

export interface TourProps {
  snapshot: Accessor<TourSnapshot>;
  status: Accessor<Status | null>;
  rules: Accessor<readonly RuleConfig[]>;
  /** What the tour does through the panel when a control isn't on screen. */
  calls: Record<Call, () => Promise<unknown> | undefined>;
  /** Receives a function that starts the tour from the beginning, for ⌘K. */
  bindStart: (start: () => void) => void;
}

const wait = (ms: number) =>
  new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });
const frame = () =>
  new Promise<void>((resolve) => {
    requestAnimationFrame(() => {
      resolve();
    });
  });

function visible(el: Element): el is HTMLElement {
  if (!(el instanceof HTMLElement) || !el.isConnected) return false;
  if (el.closest("[hidden], [inert]")) return false;
  const rect = el.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0;
}

/** The first element on screen for any of `selectors`, in order. */
function findTarget(selectors: readonly string[]): HTMLElement | null {
  for (const selector of selectors) {
    for (const el of document.querySelectorAll(selector)) {
      if (visible(el)) return el;
    }
  }
  return null;
}

const rectOf = (el: Element): Rect => {
  const r = el.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
};

/** Rows of the log come and go; a broken one can take a few seconds to show up. */
const PATIENCE_MS = (selector: string) => (selector.includes(".row") ? 8000 : 1500);

export function TourOverlay(props: TourProps) {
  const [state, setState] = createSignal<TourState>(OFF);
  const [steps, setSteps] = createSignal<readonly Step[]>([]);
  /** The panel as it was when the tour started, to put back. */
  const [before, setBefore] = createSignal<Before | null>(null);
  const [undone, setUndone] = createSignal<"no" | "busy" | "yes" | "failed">("no");
  const [announcement, setAnnouncement] = createSignal("");
  /** What the cursor is working on; the spotlight follows it. */
  const [acting, setActing] = createSignal<HTMLElement | null>(null);
  const [spot, setSpot] = createSignal<Rect | null>(null);
  const [cardAt, setCardAt] = createSignal<Point & { side: Side }>({ x: 0, y: 0, side: "center" });
  /** The panel as it was when this step began. */
  const [entry, setEntry] = createSignal<TourSnapshot>(untrack(() => props.snapshot()));
  let card: HTMLDivElement | undefined;
  let title: HTMLHeadingElement | undefined;
  /** Where focus was when the tour started, to go back to when it ends. */
  let returnTo: HTMLElement | null = null;
  let cursor: CursorControl | undefined;
  /** Bumped to stop a "Show me" that is running. */
  let run = 0;

  const send = (event: TourEvent) => {
    setState((s) =>
      reduce(
        s,
        event,
        steps().map((step) => ({ actionable: step.done !== undefined })),
      ),
    );
  };
  const current = createMemo(() => {
    const s = state();
    return s.status === "on" ? (steps()[s.index] ?? null) : null;
  });
  const index = () => {
    const s = state();
    return s.status === "on" ? s.index : 0;
  };
  const phase = () => {
    const s = state();
    return s.status === "on" ? s.phase : "done";
  };
  const demo = () => props.status()?.demo ?? false;

  const takeBefore = (): Before => ({
    run: props.status()?.run_id ?? null,
    armed: props.status()?.armed ?? false,
    rules: props.rules().map((r) => ({ id: r.id, enabled: r.enabled })),
    added: [],
    playing:
      props.status()?.playback.state === "playing"
        ? (props.status()?.playback.scenario ?? null)
        : null,
    browser: props.status()?.device.browser === "running",
  });

  const start = (at: string | null = null, kept: Before | null = null) => {
    run++;
    const active = document.activeElement;
    returnTo = active instanceof HTMLElement && active !== document.body ? active : null;
    const list = stepsFor(props.snapshot());
    setSteps(list);
    setBefore(kept ?? takeBefore());
    setUndone("no");
    setLeftChanges(false);
    const i =
      at === null
        ? 0
        : Math.max(
            list.findIndex((s) => s.id === at),
            0,
          );
    send({ type: "start", at: i });
  };
  /** ⌘K: from the top, keeping what to put back if the tour was already on. */
  const restart = () => {
    start(null, state().status === "on" ? before() : null);
  };
  onMount(() => {
    props.bindStart(restart);
  });

  // Starts by itself once Vulna answers, on a first visit or after a reload.
  let decided = false;
  createEffect(() => {
    const status = props.status();
    if (decided || !status) return;
    decided = true;
    const saved = loadSaved();
    const auto = autoStart(saved, status.demo);
    if (auto) {
      untrack(() => {
        // What was saved under another run (another project, often, on the same
        // panel address) is not this panel's to put back.
        const kept = saved?.status === "running" ? saved.before : null;
        start(auto.at, kept?.run === status.run_id ? kept : null);
      });
    }
  });

  // Remembers where it is, and how it ended.
  createEffect(
    on(state, (s) => {
      if (s.status === "on") {
        const step = untrack(current);
        if (step) save({ status: "running", step: step.id, before: untrack(before) });
      } else if (s.status === "finished") {
        save({ status: "finished" });
      } else if (s.status === "skipped") {
        save({ status: "skipped", demo: untrack(demo) });
      }
      if (s.status !== "on") {
        run++;
        cursor?.hide();
        setActing(null);
      }
    }),
  );

  // A step counts as done once its check comes true, whoever made it so.
  createEffect(() => {
    const s = state();
    const step = current();
    if (!watching(s) || !step?.done) return;
    if (step.done(props.snapshot(), entry())) send({ type: "met" });
  });

  /** Changes only when the step does, not on every phase change within it. */
  const stepKey = createMemo(() => (state().status === "on" ? String(index()) : null));
  // Each step: a fresh card, focus on its title, and a word for screen readers.
  createEffect(
    on(stepKey, (key) => {
      if (key === null) return;
      run++;
      setActing(null);
      cursor?.hide();
      setEntry(untrack(props.snapshot));
      const step = untrack(current);
      if (!step) return;
      const chapter = CHAPTERS.findIndex((c) => c.id === step.chapter);
      setAnnouncement(
        `Tour, step ${String(index() + 1)} of ${String(steps().length)}, ${CHAPTERS[chapter]?.label ?? ""}.`,
      );
      requestAnimationFrame(() => {
        title?.focus({ preventScroll: true });
        if (card && !reducedMotion()) {
          void animate(
            card,
            { opacity: [0, 1], transform: ["translateY(8px)", "none"] },
            { duration: seconds("--t-enter", 560), ease: [0.16, 1, 0.3, 1] },
          );
        }
      });
    }),
  );
  createEffect(
    on(phase, (p, was) => {
      const step = untrack(current);
      // The button that had focus may be gone ("I'll do it") or swapped (Next).
      requestAnimationFrame(() => {
        if (document.activeElement !== document.body && document.activeElement !== null) return;
        const target = p === "waiting" && step?.target ? findTarget(step.target) : null;
        const goTo =
          target && target.tabIndex >= 0
            ? target
            : card?.querySelector<HTMLElement>(".tour-primary");
        goTo?.focus({ preventScroll: true });
      });
      if (p === "waiting") setAnnouncement("Your turn.");
      if (p !== "done" || was === undefined || was === "done") return;
      if (step?.doneText) setAnnouncement(step.doneText);
      // Brings what the step did into view, such as the drawer with its verdict.
      const result = step?.doneTarget ? findTarget(step.doneTarget) : null;
      result?.scrollIntoView({ block: "nearest", behavior: reducedMotion() ? "auto" : "smooth" });
    }),
  );

  // Keeps the spotlight and the card on the target as the panel moves.
  onMount(() => {
    let raf = 0;
    const track = () => {
      raf = requestAnimationFrame(track);
      if (state().status !== "on") return;
      const step = current();
      const busy = acting();
      const settled = phase() === "done" && step?.doneTarget ? findTarget(step.doneTarget) : null;
      const el =
        busy && visible(busy) ? busy : (settled ?? (step?.target ? findTarget(step.target) : null));
      const viewport = { width: window.innerWidth, height: window.innerHeight };
      const next = el ? spotlight(rectOf(el), viewport) : null;
      if (moved(spot(), next)) setSpot(next);
      if (!card) return;
      const size = { width: card.offsetWidth, height: card.offsetHeight };
      const at = placeCard(spot(), size, viewport);
      const was = cardAt();
      if (Math.abs(was.x - at.x) > 1 || Math.abs(was.y - at.y) > 1 || was.side !== at.side) {
        setCardAt(at);
      }
    };
    raf = requestAnimationFrame(track);
    onCleanup(() => {
      cancelAnimationFrame(raf);
    });
  });

  /** Runs one of the panel's calls; a rule it adds is the tour's to remove. */
  const call = async (name: Call) => {
    const result = await props.calls[name]();
    const was = before();
    if (name === "enable-rule" && typeof result === "string" && was) {
      setBefore({ ...was, added: [...was.added, result] });
      const step = current();
      if (step) save({ status: "running", step: step.id, before: before() });
    }
  };

  /** Waits for `selector` to be on screen, while the step is still this one. */
  const appear = async (selector: string, alive: () => boolean) => {
    const until = performance.now() + PATIENCE_MS(selector);
    while (alive() && performance.now() < until) {
      const el = findTarget([selector]);
      if (el) return el;
      await wait(120);
    }
    return null;
  };

  const click = async (selector: string, fallback: Call | undefined, alive: () => boolean) => {
    const el = await appear(selector, alive);
    if (!alive()) return;
    if (!el) {
      if (fallback) await call(fallback);
      return;
    }
    setActing(el);
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
    await frame();
    if (!alive() || !visible(el)) return;
    await cursor?.moveTo(aimAt(rectOf(el)));
    if (!alive()) return;
    await cursor?.press();
    if (!alive()) return;
    if (el.isConnected) el.click();
    else if (fallback) await call(fallback);
  };

  const showMe = async () => {
    const step = current();
    if (!step?.show) return;
    send({ type: "show" });
    const token = ++run;
    const alive = () => token === run && current() === step;
    const at = entry();
    for (const action of step.show) {
      if (!alive()) return;
      switch (action.kind) {
        case "wait":
          await wait(reducedMotion() ? Math.min(action.ms, 300) : action.ms);
          break;
        case "call":
          await call(action.call);
          break;
        case "click":
          await click(action.target, action.fallback, alive);
          break;
        case "settle": {
          const until = performance.now() + action.ms;
          while (alive() && performance.now() < until && !step.done?.(props.snapshot(), at)) {
            await wait(150);
          }
          break;
        }
      }
    }
    if (!alive()) return;
    setActing(null);
    if (!step.done?.(props.snapshot(), at)) send({ type: "stalled" });
  };

  /** Rule switches that differ from before the tour, by id. */
  const flipped = (was: Before) =>
    props.rules().filter((r) => {
      const old = was.rules.find((o) => o.id === r.id);
      return old !== undefined && old.enabled !== r.enabled;
    });
  const stillAdded = (was: Before) =>
    was.added.filter((id) => props.rules().some((r) => r.id === id));

  /** Whether the tour left something different. Edits it didn't make don't count. */
  const changed = () => {
    const was = before();
    const now = props.snapshot();
    if (!was) return false;
    return (
      was.armed !== now.armed ||
      now.playing !== was.playing ||
      (!was.browser && now.browser === "running") ||
      flipped(was).length > 0 ||
      stillAdded(was).length > 0
    );
  };

  /** Puts back what the tour changed, and only that. */
  const undo = async () => {
    const was = before();
    if (!was) return;
    setUndone("busy");
    const now = props.snapshot();
    const results = [];
    if (now.playing !== was.playing) {
      results.push(await (was.playing ? api.start({ scenario: was.playing }) : api.stop()));
    }
    if (!was.browser && now.browser === "running") results.push(await api.stopBrowser());
    for (const rule of flipped(was)) {
      results.push(await api.updateRule(rule.id, { ...rule, enabled: !rule.enabled }));
    }
    for (const id of stillAdded(was)) results.push(await api.deleteRule(id));
    if (was.armed !== props.snapshot().armed) results.push(await api.arm(was.armed));
    const failed = results.some((r) => !r.ok);
    setUndone(failed ? "failed" : "yes");
    setAnnouncement(failed ? "Some of it couldn't be put back." : "Back as it was.");
  };

  /** Ends the tour; focus goes back to the panel if it was on the card. */
  const leave = (event: TourEvent) => {
    const had = card?.contains(document.activeElement) === true;
    send(event);
    if (!had) return;
    const back =
      returnTo?.isConnected === true
        ? returnTo
        : document.querySelector<HTMLElement>("[role='tab'][aria-selected='true']");
    back?.focus({ preventScroll: true });
  };
  const next = () => {
    if (index() + 1 >= steps().length) leave({ type: "next" });
    else send({ type: "next" });
  };
  const back = () => {
    send({ type: "back" });
  };
  /** Left with changes made: a note with a way to undo them. */
  const [leftChanges, setLeftChanges] = createSignal(false);
  const skip = () => {
    const hadChanges = changed();
    leave({ type: "skip" });
    setAnnouncement("Tour closed. Start it again from the command palette.");
    setLeftChanges(hadChanges);
  };

  // Esc skips from anywhere the panel doesn't use it; arrows move between
  // steps from the card itself.
  onMount(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (state().status !== "on" || ev.defaultPrevented) return;
      if (document.querySelector("dialog[open]")) return;
      if (ev.key === "Escape") {
        const inside = card?.contains(document.activeElement) === true;
        const loose = document.activeElement === document.body || document.activeElement === null;
        if (inside || loose) {
          ev.preventDefault();
          skip();
        }
      }
    };
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      document.removeEventListener("keydown", onKey);
    });
  });
  const onCardKey = (ev: KeyboardEvent) => {
    const target = ev.target as HTMLElement;
    if (target.closest("[role='tablist'], input, textarea")) return;
    if (ev.key === "ArrowRight" && phase() !== "showing") {
      ev.preventDefault();
      if (phase() === "done") next();
    } else if (ev.key === "ArrowLeft") {
      ev.preventDefault();
      back();
    }
  };

  const last = () => index() === steps().length - 1;
  const chapterAt = () => CHAPTERS.findIndex((c) => c.id === current()?.chapter);

  return (
    <div class="tour" classList={{ on: state().status === "on" }}>
      <p class="sr-only" role="status" aria-live="polite">
        {announcement()}
      </p>
      <Show when={state().status === "on" && current()}>
        {(step) => (
          <>
            <div
              class="tour-spot"
              classList={{
                empty: spot() === null,
                met: phase() === "done" && step().done !== undefined,
                waiting: phase() === "waiting",
              }}
              aria-hidden="true"
              style={{
                transform: `translate(${String(spot()?.x ?? window.innerWidth / 2)}px, ${String(spot()?.y ?? window.innerHeight / 2)}px)`,
                width: `${String(spot()?.width ?? 0)}px`,
                height: `${String(spot()?.height ?? 0)}px`,
              }}
            />
            <div
              ref={card}
              class="tour-card frame"
              classList={{
                sheet: cardAt().side === "sheet-bottom" || cardAt().side === "sheet-top",
                wide: step().illustration === "terminal",
              }}
              role="dialog"
              aria-modal="false"
              aria-labelledby="tour-title"
              aria-describedby="tour-body"
              style={{ translate: `${String(cardAt().x)}px ${String(cardAt().y)}px` }}
              onKeyDown={onCardKey}
            >
              <div class="tour-top">
                <ol class="tour-rail" aria-label="Chapters">
                  <For each={CHAPTERS}>
                    {(c, i) => (
                      <li
                        classList={{ now: i() === chapterAt(), past: i() < chapterAt() }}
                        aria-current={i() === chapterAt() ? "step" : undefined}
                      >
                        <span class="bar" aria-hidden="true" />
                        {c.label}
                      </li>
                    )}
                  </For>
                </ol>
                <button type="button" class="btn ghost tour-skip" onClick={skip}>
                  <IconX size={15} strokeWidth={1.6} aria-hidden="true" />
                  Skip
                  <span class="sr-only"> the tour</span>
                </button>
              </div>
              <p class="tour-count mono" aria-hidden="true">
                <b>{String(index() + 1).padStart(2, "0")}</b> /{" "}
                {String(steps().length).padStart(2, "0")}
              </p>
              <h2 id="tour-title" class="tour-title" tabIndex={-1} ref={title}>
                {step().title}
              </h2>
              <p id="tour-body" class="tour-body">
                {bodyOf(step(), demo())}
              </p>
              <Switch>
                <Match when={step().illustration === "flow"}>
                  <FlowDiagram />
                </Match>
                <Match when={step().illustration === "terminal"}>
                  <CiTerminal />
                </Match>
                <Match when={step().illustration === "connect"}>
                  <ConnectTabs proxyUrl={props.status()?.proxy_url ?? null} />
                </Match>
                <Match when={step().illustration === "finale"}>
                  <Finale proxyUrl={props.status()?.proxy_url ?? null}>
                    <Show when={changed() || undone() !== "no"}>
                      <div class="tour-undo">
                        <button
                          type="button"
                          class="btn"
                          disabled={
                            undone() === "busy" || undone() === "yes" || !props.snapshot().online
                          }
                          onClick={() => void undo()}
                        >
                          <IconArrowBackUp size={16} strokeWidth={1.5} aria-hidden="true" />
                          Undo the tour's changes
                        </button>
                        <Show when={undone() === "yes"}>
                          <span class="tour-done-line">
                            <IconCheck size={15} strokeWidth={1.8} aria-hidden="true" />
                            Back as it was
                          </span>
                        </Show>
                        <Show when={undone() === "failed"}>
                          <span class="tour-fail-line">Some of it couldn't be put back.</span>
                        </Show>
                      </div>
                    </Show>
                  </Finale>
                </Match>
              </Switch>
              <Show when={phase() === "done" && step().doneText}>
                {(text) => (
                  <p class="tour-done-line">
                    <IconCheck size={15} strokeWidth={1.8} aria-hidden="true" />
                    {text()}
                  </p>
                )}
              </Show>
              <Show when={phase() === "waiting"}>
                <p class="tour-wait-line">
                  <IconPointer size={15} strokeWidth={1.5} aria-hidden="true" />
                  Your turn. The tour notices when it is done.
                </p>
              </Show>
              <Show when={!props.snapshot().online}>
                <p class="tour-wait-line">Waiting for Vulna to come back.</p>
              </Show>
              <div class="tour-actions">
                <Show when={index() > 0}>
                  <button
                    type="button"
                    class="btn ghost"
                    aria-disabled={phase() === "showing"}
                    onClick={() => {
                      if (phase() !== "showing") back();
                    }}
                  >
                    Back
                  </button>
                </Show>
                <span class="tour-gap" />
                <Switch>
                  <Match
                    when={phase() === "intro" || phase() === "waiting" || phase() === "showing"}
                  >
                    <Show when={phase() === "intro"}>
                      <button
                        type="button"
                        class="btn"
                        onClick={() => {
                          send({ type: "try" });
                        }}
                      >
                        I'll do it
                      </button>
                    </Show>
                    {/* aria-disabled while showing, so focus stays on it. */}
                    <button
                      type="button"
                      class="btn accent tour-primary"
                      aria-disabled={phase() === "showing" || !props.snapshot().online}
                      onClick={() => {
                        if (phase() !== "showing" && props.snapshot().online) void showMe();
                      }}
                    >
                      {phase() === "showing" ? "Showing" : "Show me"}
                    </button>
                  </Match>
                  <Match when={phase() === "done"}>
                    <button
                      type="button"
                      class="btn accent tour-primary"
                      onClick={() => {
                        if (last()) leave({ type: "finish" });
                        else next();
                      }}
                    >
                      {last() ? "Finish" : "Next"}
                    </button>
                  </Match>
                </Switch>
              </div>
            </div>
          </>
        )}
      </Show>
      <Show when={leftChanges() && state().status !== "on"}>
        <div class="tour-note frame" role="region" aria-label="Tour closed">
          <p>The tour left some of its changes on.</p>
          <button
            type="button"
            class="btn"
            disabled={undone() === "busy"}
            onClick={() => {
              void undo().then(() => setLeftChanges(false));
            }}
          >
            <IconArrowBackUp size={16} strokeWidth={1.5} aria-hidden="true" />
            Undo them
          </button>
          <button type="button" class="btn ghost" onClick={() => setLeftChanges(false)}>
            Keep them
          </button>
        </div>
      </Show>
      <GhostCursor
        bind={(control) => {
          cursor = control;
        }}
      />
    </div>
  );
}
