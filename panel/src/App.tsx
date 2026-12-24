import {
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import type { RequestEvent } from "./bindings/RequestEvent";
import type { RuleConfig } from "./bindings/RuleConfig";
import type { ScenarioConfig } from "./bindings/ScenarioConfig";
import { CommandPalette, type Command } from "./components/CommandPalette";
import { DeviceStage } from "./components/DeviceStage";
import { Drawer } from "./components/Drawer";
import { Log, type SelectedBy } from "./components/Log";
import { RackView } from "./components/RackView";
import { ScenariosView } from "./components/ScenariosView";
import { Endpoints } from "./components/Endpoints";
import type { FireSource } from "./components/MiniSphere";
import { ModuleCards } from "./components/ModuleCards";
import { MonitorHero } from "./components/MonitorHero";
import { Exports, Throughput, Trace } from "./components/MonitorSide";
import { Scope } from "./components/Scope";
import { TopBar, type View } from "./components/TopBar";
import { api, downloadHar, type Result } from "./lib/api";
import type { ScreenshotInfo } from "./bindings/ScreenshotInfo";
import type { Mark, Seek } from "./components/DeviceScreen";
import { indexOfSeq } from "./lib/buffer";
import { formatClock, isFaulty, statusText } from "./lib/events";
import { EventFeed } from "./lib/feed";
import { computeGlance, rateBuckets } from "./lib/metrics";
import { motionPaused, reducedMotion, setMotionPaused } from "./lib/motion";
import { describeRunning } from "./lib/running";
import {
  addFires,
  countFires,
  forgetRequests,
  pushItem,
  ruleChanges,
  type TraceItem,
} from "./lib/trace";
import { frameUrl, momentOf, screenshotFor, screenshotUrl, SETTLE_MS } from "./lib/screen";
import { createLive } from "./lib/live";
import { focusById, focusModule, OPEN_SCENARIO, SHOW_SOURCE, START_DEVICE } from "./lib/focus";
import { createRack } from "./lib/rack";
import { addMark, markLabel, renamedFrom, type ScenarioMark, type Snapshot } from "./lib/marks";
import { createScenarios } from "./lib/scenarios";
import {
  activeLabel,
  isPreset,
  isRulesBlock,
  playheadAt,
  scenarioKey,
  scenarioLabel,
  scenarioLength,
} from "./lib/timeline";
import { NETWORK_PROFILES, withProfile } from "./lib/rules";
import { TourOverlay } from "./tour/TourOverlay";
import { ruleToEnable, TUNNEL, type Call, type TourSnapshot } from "./tour/steps";

/** Only `#/…` hashes are routes; plain anchors (skip links) leave the view alone. */
function viewFromHash(current: View): View {
  const hash = window.location.hash.toLowerCase();
  if (!hash.startsWith("#/")) return current;
  if (hash === "#/device") return "device";
  if (hash === "#/rack") return "rack";
  if (hash === "#/scenarios") return "scenarios";
  return "monitor";
}

export function App() {
  const live = createLive();
  onCleanup(live.dispose);
  const rack = createRack(live.rules);
  const scenarios = createScenarios(live.scenarios);
  const [presets, setPresets] = createSignal<ScenarioConfig[]>([]);
  /** Presets ship with the binary, so they are fetched once and kept. */
  const loadPresets = () => {
    if (presets().length > 0) return;
    void api.presets().then((r) => {
      if (r.ok) setPresets(r.value);
    });
  };
  const [view, setView] = createSignal<View>(viewFromHash("monitor"));
  /** Device mode lays the Monitor out around the app's screen. */
  const deviceMode = () => view() === "device";
  // The screen mounts on the first visit and stays, so the app keeps its state
  // across tab switches.
  const [deviceSeen, setDeviceSeen] = createSignal(deviceMode());
  createEffect(() => {
    if (deviceMode()) setDeviceSeen(true);
  });
  const [armError, setArmError] = createSignal<string | null>(null);
  const [picked, setPicked] = createSignal<RequestEvent | null>(null);
  /** The server run the picked request belongs to. */
  let pickedRun: number | null = null;
  // A restarted Vulna numbers its requests from 1 again; a pick from before
  // would point at some other request.
  createEffect(
    on(
      () => live.status()?.run_id,
      (now, before) => {
        if (before !== undefined && now !== before) setPicked(null);
      },
    ),
  );
  /**
   * The picked request as the buffer holds it now: its body may have ended since
   * it was picked. Once it leaves the buffer the last known copy stays.
   */
  const selected = createMemo(() => {
    const p = picked();
    if (!p) return null;
    const events = live.events();
    const now = events[indexOfSeq(events, p.seq)];
    return now?.id === p.id && now.started_at_ms === p.started_at_ms ? now : p;
  });
  const stacked = window.matchMedia("(max-width: 1100px)");
  /** Where the Device view's drawer moves below the log (as in the CSS). */
  const deviceStacked = window.matchMedia("(max-width: 1360px)");
  const online = () => live.connection() === "open";
  let openPalette: (query?: string) => void = () => undefined;
  // Errors from before a disconnect may no longer hold once Vulna is back.
  createEffect(
    on(online, (now, before) => {
      if (now && before === false) {
        rack.clearErrors();
        scenarios.clearErrors();
      }
      if (now) loadPresets();
    }),
  );
  // A fetch that failed is tried again on the way into the Scenarios view.
  createEffect(
    on(view, (v) => {
      if (v === "scenarios" && online()) loadPresets();
    }),
  );
  const armed = () => live.status()?.armed ?? false;

  const allScenarios = () => [...scenarios.list(), ...presets()];
  const findScenario = (id: string | null | undefined) =>
    id ? allScenarios().find((s) => s.id === id) : undefined;
  const loadedScenario = () => findScenario(live.status()?.playback.scenario);
  /**
   * Block changes for the chart, worked out as each playback message arrives,
   * against the scenario as it was then.
   */
  const [marks, setMarks] = createSignal<readonly ScenarioMark[]>([]);
  let lastSnapshot: Snapshot | undefined;
  /** Old ids of scenarios renamed while playing, to the id they have now. */
  const renames = new Map<string, string>();
  createEffect(
    on(
      () => live.status()?.playback,
      (p) => {
        if (!p) return;
        const s = findScenario(p.scenario);
        const now: Snapshot = {
          scenario: p.scenario,
          name: s ? scenarioLabel(s) : (p.scenario ?? ""),
          state: p.state,
          on: activeLabel(s, p.active),
          at_ms: p.at_ms,
          position_ms: p.position_ms,
          iteration: p.iteration,
        };
        const old = renamedFrom(lastSnapshot, now);
        const id = now.scenario;
        if (id !== null) {
          for (const [from, to] of renames) if (to === old) renames.set(from, id);
          if (old !== null) renames.set(old, id);
          renames.delete(id);
        }
        // The first snapshot after loading is where things stand, not a change.
        if (lastSnapshot) setMarks((all) => addMark(all, lastSnapshot, now));
        lastSnapshot = now;
      },
    ),
  );
  const chartMarks = createMemo(() => marks().map((m) => ({ atMs: m.at_ms, label: markLabel(m) })));

  /** New events as they arrive, for the sphere, the waveform, the cards and the trace. */
  const feed = new EventFeed();
  createEffect(() => {
    feed.update(live.events(), untrack(live.history));
  });
  /** Listeners for each rule's fires, for the module cards' spheres. */
  const fireListeners = new Map<string, Set<() => void>>();
  const fireSource: FireSource = (rule, listener) => {
    const set = fireListeners.get(rule) ?? new Set();
    set.add(listener);
    fireListeners.set(rule, set);
    return () => {
      set.delete(listener);
    };
  };
  /** What Vulna did, for the Monitor's activity list. */
  const [trace, setTrace] = createSignal<readonly TraceItem[]>([]);
  onCleanup(
    feed.subscribe(({ events, initial }) => {
      if (initial) return;
      for (const e of events) {
        for (const a of e.applied) {
          for (const listener of fireListeners.get(a.rule_id) ?? []) listener();
          // A scenario's own sphere flares for any of its blocks.
          if (a.scenario)
            for (const listener of fireListeners.get(scenarioKey(a.scenario.scenario)) ?? [])
              listener();
        }
      }
      if (events.some((e) => e.applied.length > 0)) setTrace((items) => addFires(items, events));
    }),
  );
  createEffect(
    on(
      () => (live.status() ? live.status()?.armed : undefined),
      (now, before) => {
        if (now === undefined || before === undefined || now === before) return;
        setTrace((items) =>
          pushItem(items, {
            at: Date.now(),
            kind: "arm",
            text: now ? "Armed" : "Disarmed",
            detail: now ? "Rules apply to traffic" : "SAFE: traffic passes untouched",
            fail: false,
          }),
        );
      },
    ),
  );
  createEffect(
    on(
      () => live.status()?.capture.enabled,
      (now, before) => {
        if (now === undefined || before === undefined || now === before) return;
        setTrace((items) =>
          pushItem(items, {
            at: Date.now(),
            kind: "capture",
            text: now ? "Body capture on" : "Body capture off",
            detail: now ? "Vulna keeps headers and bodies" : "Vulna keeps timings only",
            fail: false,
          }),
        );
      },
    ),
  );
  createEffect(
    on(
      () => marks().at(-1),
      (mark, before) => {
        // A rename while playing swaps the mark object but changes nothing.
        const same =
          before !== undefined &&
          mark !== undefined &&
          mark.at_ms === before.at_ms &&
          mark.on === before.on &&
          mark.started === before.started &&
          mark.stopped === before.stopped;
        if (!mark || same) return;
        setTrace((items) =>
          pushItem(items, {
            at: mark.at_ms,
            kind: "scenario",
            text: markLabel(mark),
            detail: mark.stopped || mark.started ? "scenario" : `${mark.name}, blocks changed`,
            fail: false,
          }),
        );
      },
    ),
  );
  // A restarted Vulna numbers its requests from 1 again: the list's links to
  // requests from the earlier run would open other requests.
  createEffect(
    on(
      () => live.status()?.run_id,
      (now, before) => {
        if (before !== undefined && now !== before) setTrace(forgetRequests);
      },
    ),
  );
  let knownRules: readonly RuleConfig[] | null = null;
  let knownRun: number | undefined;
  createEffect(
    on(live.rules, (rules) => {
      // The list a run starts with is where things stand, not a change.
      const run = untrack(() => live.status()?.run_id);
      if (knownRules && run !== undefined && run === knownRun) {
        const changes = ruleChanges(knownRules, rules, Date.now());
        if (changes.length > 0)
          setTrace((items) => changes.reduce((all, change) => pushItem(all, change), items));
      }
      knownRules = rules;
      knownRun = run;
    }),
  );
  let wasOpen = false;
  let reconnecting = false;
  createEffect(
    on(
      () => live.connection(),
      (now, before) => {
        if (before === undefined || now === before || now === "connecting") return;
        // Connecting the first time is not news; losing it and getting it back is.
        if (now === "open" && !reconnecting) {
          wasOpen = true;
          return;
        }
        if (now === "closed" && (!wasOpen || reconnecting)) return;
        reconnecting = now === "closed";
        setTrace((items) =>
          pushItem(items, {
            at: Date.now(),
            kind: "connection",
            text: now === "open" ? "Connected to Vulna" : "Lost the connection to Vulna",
            detail: now === "open" ? "The live feed is back" : "Retrying",
            fail: now !== "open",
          }),
        );
      },
    ),
  );

  // Readouts slide once a second, even without traffic, but stand still while
  // disconnected, where sliding would make it look like traffic stopped.
  const [now, setNow] = createSignal(Date.now());
  const clock = setInterval(() => {
    if (online()) setNow(Date.now());
  }, 1000);
  onCleanup(() => {
    clearInterval(clock);
  });
  const glance = createMemo(() => computeGlance(untrack(live.samples), now()));
  const buckets = createMemo(() => rateBuckets(untrack(live.samples), now()));
  /**
   * How often each rule fired in the last 10 s, and each playing scenario's
   * tracks under `scenarioKey(id, track)`.
   */
  const firesByRule = createMemo(() => countFires(untrack(live.events), now() - 10_000, renames));
  /** Rack rules the playing scenario's active blocks turned on. */
  const scenarioRules = createMemo(() => {
    const p = live.status()?.playback;
    const s = loadedScenario();
    if (!p || p.state === "stopped" || !s) return new Set<string>();
    return new Set(
      p.active.flatMap((i) => {
        const b = s.block[i];
        return b && isRulesBlock(b) ? b.rules : [];
      }),
    );
  });
  const running = createMemo(() => {
    now();
    const p = live.status()?.playback ?? null;
    return describeRunning({
      armed: armed(),
      rules: live.rules(),
      playback: p,
      position: p ? playheadAt(p, live.playbackAt(), performance.now()) : 0,
      scenario: loadedScenario(),
    });
  });
  const showView = (next: View) => {
    setView(next);
    const hash = `#/${next}`;
    if (window.location.hash !== hash) history.replaceState(null, "", hash);
  };
  onMount(() => {
    const onHash = () => setView((current) => viewFromHash(current));
    window.addEventListener("hashchange", onHash);
    onCleanup(() => {
      window.removeEventListener("hashchange", onHash);
    });
  });

  const arm = async (next: boolean) => {
    const result = await api.arm(next);
    setArmError(result.ok ? null : result.message);
  };

  const capture = async (enabled: boolean) => {
    const result = await api.capture(enabled);
    return result.ok ? null : result.message;
  };
  const capturing = () => live.status()?.capture.enabled ?? false;

  /** Where the Device view's recording goes when a request is picked. */
  const [seek, setSeek] = createSignal<Seek | null>(null);
  let seeks = 0;
  /**
   * `jump` is a pick from somewhere far from the details (the sphere, the
   * activity list, the endpoints), which brings the details into view.
   */
  const select = (event: RequestEvent, by: SelectedBy | "jump") => {
    pickedRun = live.status()?.run_id ?? null;
    setPicked(event);
    if (deviceMode()) setSeek({ atMs: momentOf(event), key: ++seeks });
    // On narrow screens the drawer sits below the log; bring it into view for a
    // tap or click. Keyboard users stay in the list and hear the row instead.
    // In device mode it sits beside the screen, or below the log under 1360 px.
    const below = deviceMode() ? deviceStacked.matches : stacked.matches;
    if (by === "jump" && (!deviceMode() || below)) {
      document
        .getElementById("details")
        ?.scrollIntoView({ block: "nearest", behavior: reducedMotion() ? "auto" : "smooth" });
    } else if (by === "pointer" && below) {
      document
        .getElementById("details")
        ?.scrollIntoView({ block: "start", behavior: reducedMotion() ? "auto" : "smooth" });
    }
  };

  /** Broken requests, marked on the recording's timeline. */
  const breakMarks = createMemo((): Mark[] =>
    deviceMode()
      ? live
          .events()
          .filter(isFaulty)
          .map((e) => ({ atMs: momentOf(e), label: `${statusText(e)} ${e.method} ${e.path}` }))
      : [],
  );
  /** A screenshot picked in the gallery: its request, and the moment it shows. */
  const pickShot = (shot: ScreenshotInfo) => {
    const events = live.events();
    const event = events[indexOfSeq(events, shot.seq)];
    if (event && event.seq === shot.seq && live.status()?.run_id === shot.run_id) {
      pickedRun = shot.run_id;
      setPicked(event);
    }
    setSeek({ atMs: shot.at_ms, key: ++seeks });
  };
  /** What the screen showed for the picked request, when Vulna has it. */
  const screenFor = (event: RequestEvent | null) => {
    if (!event) return null;
    const shot = screenshotFor(live.screenshots(), event, pickedRun);
    const settle = `${String(SETTLE_MS / 1000)} s after the response`;
    if (shot) {
      return {
        src: screenshotUrl(shot.id, shot.run_id),
        caption: `Screenshot taken ${settle}. The screen last changed at ${formatClock(shot.at_ms)}.`,
      };
    }
    const device = live.status()?.device;
    const from = device?.recording.from_ms;
    const to = device?.recording.to_ms ?? from;
    const moment = momentOf(event);
    if (from == null || to == null || moment < from) return null;
    // After the browser stopped, the last frame says nothing about later
    // requests. While it runs, the screen stays as last painted until it
    // changes, and Vulna reports its recording every few seconds.
    const running = device?.browser === "running";
    if (!running && moment > to + 1000) return null;
    return {
      // Asked again once the recording reaches the moment.
      src: `${frameUrl(moment)}&settled=${String(to >= moment)}`,
      caption: `From the recording, ${settle}.`,
    };
  };

  /** Closes the floating drawer and goes back to the log. */
  const closeDetails = () => {
    setPicked(null);
    document.querySelector<HTMLElement>("#log .rows")?.focus();
  };

  let openImport: () => void = () => undefined;
  let startTour: () => void = () => undefined;
  /** What the tour sees of the panel. */
  const tourSnapshot = createMemo(
    (): TourSnapshot => {
      const status = live.status();
      const playback = status?.playback;
      const pick = selected();
      return {
        online: online(),
        demo: status?.demo ?? false,
        armed: armed(),
        rules: live.rules().map((r) => ({ id: r.id, enabled: r.enabled })),
        view: view(),
        picked: pick !== null,
        pickKey: pick?.seq ?? null,
        pickedBroken: pick !== null && isFaulty(pick),
        chromium: (status?.device.chromium ?? null) !== null,
        browser: status?.device.browser ?? "stopped",
        frontend: (status?.frontend ?? null) !== null,
        playing: playback && playback.state === "playing" ? playback.scenario : null,
      };
    },
    undefined,
    {
      equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
    },
  );
  /** What the tour's "Show me" does when a control isn't on screen. */
  const tourCalls: Record<Call, () => Promise<unknown> | undefined> = {
    arm: () => arm(true),
    "enable-rule": async () => {
      const id = ruleToEnable(tourSnapshot());
      const rule = id ? live.rules().find((r) => r.id === id) : undefined;
      if (rule) {
        if (!rule.enabled) rack.toggle(rule.id);
        return;
      }
      // An empty Rack gets an Error module, switched on once the panel has it.
      const added = await rack.add("error");
      for (let i = 0; added && i < 30; i++) {
        const now = live.rules().find((r) => r.id === added);
        if (now) {
          if (!now.enabled) rack.toggle(added);
          break;
        }
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
      // The tour removes it again on undo.
      return added ?? undefined;
    },
    "show-monitor": () => {
      showView("monitor");
      return undefined;
    },
    "show-device": () => {
      showView("device");
      return undefined;
    },
    "show-rack": () => {
      showView("rack");
      return undefined;
    },
    "show-scenarios": () => {
      showView("scenarios");
      return undefined;
    },
    "pick-broken": () => {
      const events = live.events();
      const event = events.findLast(isFaulty) ?? events.at(-1);
      if (event) select(event, "jump");
      return undefined;
    },
    "use-chromium": () => {
      document.dispatchEvent(new CustomEvent(SHOW_SOURCE, { detail: "chromium" }));
      return undefined;
    },
    "start-chromium": () => {
      document.dispatchEvent(new CustomEvent(START_DEVICE));
      return undefined;
    },
    "pick-tunnel": () => {
      document.dispatchEvent(new CustomEvent(OPEN_SCENARIO, { detail: TUNNEL }));
      return undefined;
    },
    "play-tunnel": () => {
      const p = live.status()?.playback;
      if (p?.scenario === TUNNEL && p.state === "playing") return undefined;
      return api.start({ scenario: TUNNEL });
    },
    // Close to the tunnel, so it comes while the card is still up.
    "near-tunnel": async () => {
      for (let i = 0; i < 20; i++) {
        const p = live.status()?.playback;
        if (p?.scenario === TUNNEL && p.state === "playing") {
          if (p.position_ms < 26_000) await api.seek(26_000);
          return;
        }
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    },
  };
  /** Why the last scenario command from ⌘K failed. */
  const [commandError, setCommandError] = createSignal<string | null>(null);
  /**
   * Pause, resume and stop for the loaded scenario (`own`), and Play for the
   * others, which go further down the list.
   */
  const scenarioCommands = (): { own: Command[]; plays: Command[] } => {
    const p = live.status()?.playback;
    const loadedId = p && p.state !== "stopped" ? p.scenario : null;
    // Before the presets arrive the loaded one may be unknown; its id will do.
    const loadedName = loadedId ? (findScenario(loadedId)?.name ?? loadedId) : null;
    const run = (call: () => Promise<Result<unknown>>) => () => {
      void call().then((r) => {
        setCommandError(r.ok ? null : r.message);
      });
    };
    const own: Command[] = loadedName
      ? [
          p?.state === "playing"
            ? {
                id: "scenario-pause",
                label: `Pause ${loadedName}`,
                hint: "scenario",
                disabled: !online(),
                run: run(api.pause),
              }
            : {
                id: "scenario-resume",
                label: `Resume ${loadedName}`,
                hint: "scenario, arms Vulna",
                disabled: !online(),
                run: run(api.resume),
              },
          {
            id: "scenario-stop",
            label: `Stop ${loadedName}`,
            hint: "scenario",
            disabled: !online(),
            run: run(api.stop),
          },
        ]
      : [];
    return {
      own,
      plays: allScenarios()
        .filter((s) => s.id !== loadedId)
        .map((s) => ({
          id: `scenario-play-${s.id}`,
          label: `Play ${scenarioLabel(s)}`,
          // Two scenarios can share a name; the id tells them apart.
          hint: isPreset(s) ? "preset, arms Vulna" : `scenario ${s.id}, arms Vulna`,
          disabled: !online() || scenarioLength(s) === 0,
          run: run(() => api.start({ scenario: s.id })),
        })),
    };
  };

  const commands = (): Command[] => [
    {
      id: "arm",
      label: armed() ? "Disarm Vulna (SAFE)" : "Arm Vulna",
      hint: "ARM switch",
      disabled: !online(),
      run: () => void arm(!armed()),
    },
    {
      id: "capture",
      label: capturing() ? "Turn body capture off" : "Turn body capture on",
      hint: "capture headers and bodies",
      disabled: !online(),
      run: () => void capture(!capturing()),
    },
    {
      id: "motion",
      label: motionPaused() ? "Resume the panel's motion" : "Pause the panel's motion",
      hint: "spheres, waveform and other animation",
      run: () => {
        setMotionPaused(!motionPaused());
      },
    },
    {
      id: "tour",
      label: "Start the tour",
      hint: "a walk through Vulna, step by step",
      disabled: live.status() === null,
      run: () => {
        startTour();
      },
    },
    {
      id: "har",
      label: "Export the request log as HAR",
      hint: "download",
      disabled: !online(),
      run: () => {
        downloadHar(false);
      },
    },
    {
      id: "monitor",
      label: "Go to Monitor",
      hint: "view",
      run: () => {
        showView("monitor");
        focusById("log");
      },
    },
    {
      id: "device",
      label: "Go to Device",
      hint: "view, your app's screen",
      run: () => {
        showView("device");
        focusById(live.status()?.frontend ? "dv-address" : "log");
      },
    },
    {
      id: "rack",
      label: "Go to Rack",
      hint: "view",
      run: () => {
        showView("rack");
        focusById("rack-title");
      },
    },
    ...scenarioCommands().own,
    {
      id: "import-scenario",
      label: "Import a scenario",
      hint: "scenarios",
      disabled: !online(),
      run: () => {
        showView("scenarios");
        openImport();
      },
    },
    {
      id: "scenarios",
      label: "Go to Scenarios",
      hint: "view",
      run: () => {
        showView("scenarios");
        focusById("scenarios-title");
      },
    },
    {
      id: "add-latency",
      label: "Add a Latency module",
      hint: "rack",
      disabled: !online(),
      run: () => {
        showView("rack");
        void rack.add("latency").then((id) => {
          if (id) focusModule(id);
          else focusById("add-open");
        });
      },
    },
    {
      id: "add-error",
      label: "Add an Error module",
      hint: "rack",
      disabled: !online(),
      run: () => {
        showView("rack");
        void rack.add("error").then((id) => {
          if (id) focusModule(id);
          else focusById("add-open");
        });
      },
    },
    ...(
      [
        ["drop", "Add a Drop module"],
        ["timeout", "Add a Timeout module"],
        ["bandwidth", "Add a Bandwidth module"],
        ["offline", "Add an Offline module"],
      ] as const
    ).map(([kind, label]) => ({
      id: `add-${kind}`,
      label,
      hint: "rack",
      disabled: !online(),
      run: () => {
        showView("rack");
        void rack.add(kind).then((id) => {
          if (id) focusModule(id);
          else focusById("add-open");
        });
      },
    })),
    {
      id: "add-mutate",
      label: "Add a Mutate module",
      hint: "rack",
      disabled: !online(),
      run: () => {
        showView("rack");
        void rack.add("mutate").then((id) => {
          if (id) focusModule(id);
          else focusById("add-open");
        });
      },
    },
    ...scenarioCommands().plays,
    ...rack.rules().flatMap((rule) =>
      rule.module === "bandwidth"
        ? NETWORK_PROFILES.filter((p) => p.value !== "custom" && p.value !== rule.profile).map(
            (p) => ({
              id: `profile-${rule.id}-${p.value}`,
              label: `Throttle ${rule.id} to ${p.label}`,
              hint: "bandwidth module",
              disabled: !online(),
              run: () => {
                rack.edit(rule.id, "profile", (x) => withProfile(x, p.value), true);
              },
            }),
          )
        : [],
    ),
    ...rack.rules().map((rule) => ({
      id: `toggle-${rule.id}`,
      label: `Turn ${rule.id} ${rule.enabled ? "off" : "on"}`,
      hint: `${rule.module} module`,
      disabled: !online(),
      run: () => {
        rack.toggle(rule.id);
      },
    })),
  ];

  return (
    <>
      <a
        class="skip"
        href={
          view() === "rack" ? "#rack-title" : view() === "scenarios" ? "#scenarios-title" : "#log"
        }
      >
        {view() === "rack"
          ? "Skip to the rack"
          : view() === "scenarios"
            ? "Skip to the scenarios"
            : "Skip to the request log"}
      </a>
      <TopBar
        status={live.status()}
        connection={live.connection()}
        view={view()}
        onView={showView}
        onArm={arm}
        armError={armError()}
        onPalette={() => {
          openPalette();
        }}
        onAddModule={() => {
          openPalette("add module");
        }}
      />
      <main class="view" classList={{ stale: !online() && live.status() !== null }}>
        {/* The Monitor stays mounted so its chart and selection survive a tab switch.
            Device mode is the same panel with the app's screen beside the traffic. */}
        <div
          id="view-monitor"
          role="tabpanel"
          aria-labelledby={deviceMode() ? "tab-device" : "tab-monitor"}
          hidden={view() !== "monitor" && !deviceMode()}
          class="mon"
          classList={{ "device-mode": deviceMode(), "with-details": selected() !== null }}
        >
          <Show when={deviceMode()}>
            <h1 class="sr-only">Device</h1>
          </Show>
          <Show when={deviceSeen()}>
            <section class="dv-stage" aria-label="Your app" hidden={!deviceMode()}>
              <DeviceStage
                frontend={live.status()?.frontend ?? null}
                device={live.status()?.device ?? null}
                online={online()}
                seek={seek()}
                marks={breakMarks()}
                screenshots={live.screenshots()}
                onShot={pickShot}
                feed={feed}
              />
            </section>
          </Show>
          <div class="mon-main">
            <div class="dash">
              <header class="mon-head">
                <h1 hidden={deviceMode()}>Monitor</h1>
              </header>
              <div class="dash-main">
                <MonitorHero
                  connection={live.connection()}
                  hasStatus={live.status() !== null}
                  armed={armed()}
                  glance={glance()}
                  running={running()}
                  playback={live.status()?.playback ?? null}
                  feed={feed}
                  logged={live.events().length}
                  selected={selected()}
                  onSelect={(e) => {
                    select(e, "jump");
                  }}
                  onArm={(next) => void arm(next)}
                  onScenario={(action) => {
                    const call =
                      action === "pause" ? api.pause : action === "resume" ? api.resume : api.stop;
                    void call().then((r) => {
                      setCommandError(r.ok ? null : r.message);
                    });
                  }}
                  onRack={() => {
                    showView("rack");
                    focusById("rack-title");
                  }}
                  onPalette={() => {
                    openPalette();
                  }}
                />
                <ModuleCards
                  rules={live.rules()}
                  scenarioRules={scenarioRules()}
                  fires={firesByRule()}
                  armed={armed()}
                  online={online()}
                  fireSource={fireSource}
                  onToggle={(id) => {
                    rack.toggle(id);
                  }}
                  onOpen={(id) => {
                    showView("rack");
                    focusModule(id);
                  }}
                  onRack={() => {
                    showView("rack");
                    focusById("rack-title");
                  }}
                />
                <section class="traffic" aria-labelledby="traffic-title">
                  <div class="scope-head">
                    <h2 class="lbl" id="traffic-title">
                      Traffic, last 60 s
                    </h2>
                    <div class="legend" aria-hidden="true">
                      <span>
                        <i class="l-pass" />
                        passed
                      </span>
                      <span>
                        <i class="l-hit" />
                        broken by a module
                      </span>
                      <span>
                        <i class="l-pick" />
                        picked
                      </span>
                    </div>
                  </div>
                  <Scope
                    events={live.events()}
                    selected={selected()}
                    onSelect={select}
                    reducedMotion={reducedMotion()}
                    live={online()}
                    marks={chartMarks()}
                  />
                </section>
              </div>
              <aside class="dash-side" aria-label="Throughput, activity and exports">
                <Throughput buckets={buckets()} glance={glance()} />
                <Trace
                  items={trace()}
                  onPick={(seq) => {
                    const events = live.events();
                    const event = events[indexOfSeq(events, seq)];
                    if (event) select(event, "jump");
                  }}
                  onClear={() => setTrace([])}
                />
                <Exports online={online()} />
              </aside>
            </div>
            <div
              class="split"
              id="log"
              tabIndex={-1}
              onKeyDown={(ev) => {
                // Esc in the log or the floating drawer puts the details away.
                if (ev.key === "Escape" && deviceMode() && selected() && !ev.defaultPrevented) {
                  ev.preventDefault();
                  closeDetails();
                }
              }}
            >
              <Log events={live.events()} selected={selected()} onSelect={select} />
              <Drawer
                event={selected()}
                capture={live.status()?.capture ?? null}
                online={online()}
                onCapture={capture}
                runId={selected() ? pickedRun : null}
                screen={screenFor(selected())}
                onClose={deviceMode() ? closeDetails : undefined}
              />
            </div>
            <Endpoints
              events={live.events()}
              now={now()}
              onInspect={(e) => {
                select(e, "jump");
              }}
            />
          </div>
        </div>
        <div id="view-rack" role="tabpanel" aria-labelledby="tab-rack" hidden={view() !== "rack"}>
          <RackView
            rack={rack}
            armed={armed()}
            online={online()}
            savePath={live.status()?.config_path ?? null}
            fires={firesByRule()}
            fireSource={fireSource}
            scenarioRules={scenarioRules()}
          />
        </div>
        <div
          id="view-scenarios"
          role="tabpanel"
          aria-labelledby="tab-scenarios"
          hidden={view() !== "scenarios"}
        >
          <ScenariosView
            scenarios={scenarios}
            presets={presets()}
            rules={rack.rules()}
            playback={live.status()?.playback ?? null}
            playbackAt={live.playbackAt()}
            online={online()}
            armed={armed()}
            savePath={live.status()?.config_path ?? null}
            visible={view() === "scenarios"}
            reducedMotion={reducedMotion()}
            feed={feed}
            fires={firesByRule()}
            fireSource={fireSource}
            bindImport={(open) => {
              openImport = open;
            }}
          />
        </div>
      </main>
      <Show when={commandError()}>
        {(message) => (
          <p class="field-error cmd-error" role="alert">
            {message()}
            <button type="button" class="btn ghost small" onClick={() => setCommandError(null)}>
              Dismiss
            </button>
          </p>
        )}
      </Show>
      <CommandPalette
        commands={commands()}
        bindOpen={(open) => {
          openPalette = open;
        }}
      />
      <TourOverlay
        snapshot={tourSnapshot}
        status={live.status}
        rules={live.rules}
        calls={tourCalls}
        bindStart={(start) => {
          startTour = start;
        }}
      />
    </>
  );
}
