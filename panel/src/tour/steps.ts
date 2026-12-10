/**
 * The tour's steps, as data: what each step points at, what "Show me" does,
 * when the step counts as done, and what the card says. The overlay reads
 * these; nothing here touches the page.
 */
import type { BrowserState } from "../bindings/BrowserState";

export type ChapterId = "connect" | "break" | "device" | "ci";

export const CHAPTERS: readonly { id: ChapterId; label: string }[] = [
  { id: "connect", label: "Connect" },
  { id: "break", label: "Break" },
  { id: "device", label: "Device" },
  { id: "ci", label: "CI" },
];

/** What the tour can see of the panel, worked out from its live state. */
export interface TourSnapshot {
  online: boolean;
  /** Vulna runs with `--demo`. */
  demo: boolean;
  armed: boolean;
  rules: readonly { id: string; enabled: boolean }[];
  view: "monitor" | "device" | "rack" | "scenarios";
  /** A request is picked and the drawer shows it. */
  picked: boolean;
  /** Which one, so a step can tell a new pick from an old one. */
  pickKey: number | null;
  /** The picked request was broken by a module. */
  pickedBroken: boolean;
  /** The Device view's Chromium: found, and running. */
  chromium: boolean;
  browser: BrowserState;
  /** Vulna serves a frontend the Device view can show. */
  frontend: boolean;
  /** The scenario playing, if one is. */
  playing: string | null;
}

/** One thing "Show me" does. Named calls are the overlay's own. */
export type Action =
  | { kind: "click"; target: string; fallback?: Call }
  | { kind: "wait"; ms: number }
  | { kind: "call"; call: Call }
  /** Waits for the step's own check, up to `ms`. */
  | { kind: "settle"; ms: number };

/** What the overlay can do through the API when a control isn't on screen. */
export type Call =
  | "arm"
  | "enable-rule"
  | "show-monitor"
  | "show-device"
  | "show-rack"
  | "show-scenarios"
  | "pick-broken"
  | "use-chromium"
  | "start-chromium"
  | "pick-tunnel"
  | "play-tunnel"
  | "near-tunnel";

export type Illustration = "flow" | "connect" | "terminal" | "finale";

export interface Step {
  id: string;
  chapter: ChapterId;
  title: string;
  /** One or two short lines. `demo` replaces it under `vulna --demo`. */
  body: string;
  demoBody?: string;
  /** What the spotlight sits on; the first selector that matches wins. */
  target?: readonly string[];
  /** Where the spotlight moves once the step is done, to show what it did. */
  doneTarget?: readonly string[];
  illustration?: Illustration;
  /**
   * The view the step happens in. "Show me" opens it first, so the step works
   * from wherever the viewer is, after Back too.
   */
  view?: TourSnapshot["view"];
  /** What "Show me" does, in order. Without it the step is read, not done. */
  show?: readonly Action[];
  /**
   * When the step's thing has happened, whoever did it. `entry` is the panel
   * as it was when the step began.
   */
  done?: (s: TourSnapshot, entry: TourSnapshot) => boolean;
  /** Said once the step is done. */
  doneText?: string;
  /** Whether the step can be shown at all; skipped otherwise. */
  when?: (s: TourSnapshot) => boolean;
}

/** The rule the demo app shows off best: its list fails with Try again. */
export const DEMO_RULE = "items-500";
export const TUNNEL = "preset:subway-tunnel";

/** The rule "Show me" switches on: the demo's, or the first one in the Rack. */
export function ruleToEnable(s: TourSnapshot): string | null {
  if (s.rules.some((r) => r.id === DEMO_RULE)) return DEMO_RULE;
  return s.rules[0]?.id ?? null;
}

export const anyRuleOn = (s: TourSnapshot): boolean => s.rules.some((r) => r.enabled);

export const STEPS: readonly Step[] = [
  {
    id: "welcome",
    chapter: "connect",
    title: "Vulna sits between your app and its API",
    body: "Every call your app makes goes through Vulna's proxy. Vulna can slow it, fail it or cut it, and you watch what the app does.",
    demoBody:
      "The demo app is already connected and making calls. You'll break a few of them as you go.",
    illustration: "flow",
  },
  {
    id: "connect",
    chapter: "connect",
    title: "Point your app at the proxy",
    body: "Set your app's API address to the proxy. Pick where your app runs.",
    demoBody:
      "The demo app already calls this address. For your own app, set its API address to the proxy.",
    target: [".top .route"],
    illustration: "connect",
  },
  {
    id: "arm",
    chapter: "break",
    title: "Turn ARM on",
    body: "Vulna starts SAFE: traffic passes untouched. ARM lets the rules fire.",
    target: ["button.arm"],
    show: [
      { kind: "click", target: "button.arm", fallback: "arm" },
      { kind: "settle", ms: 4000 },
    ],
    done: (s) => s.armed,
    doneText: "Armed. Rules now apply to traffic.",
  },
  {
    id: "rule",
    view: "rack",
    chapter: "break",
    title: "Switch a rule on",
    body: "Each module in the Rack is a rule. Switch one on and it starts breaking matching requests.",
    demoBody: "items-500 answers the demo's item list with a 500. Switch it on in the Rack.",
    target: [
      'button.sw[aria-label="items-500 on"]',
      ".rack .mod button.sw",
      "#add-open",
      "#tab-rack",
    ],
    show: [
      { kind: "click", target: "#tab-rack", fallback: "show-rack" },
      { kind: "wait", ms: 500 },
      {
        kind: "click",
        target: 'button.sw[aria-label="items-500 on"]',
        fallback: "enable-rule",
      },
      { kind: "settle", ms: 4000 },
    ],
    done: anyRuleOn,
    doneText: "The rule is on.",
  },
  {
    id: "sphere",
    view: "monitor",
    chapter: "break",
    title: "Watch it break",
    body: "Each particle is a request. Red ones are requests a rule broke.",
    target: [".hero-visual", ".hero"],
    show: [
      { kind: "click", target: "#tab-monitor", fallback: "show-monitor" },
      { kind: "wait", ms: 2500 },
    ],
    done: (s) => s.view === "monitor",
    doneText: "Back on the Monitor. Red flares are the rule at work.",
  },
  {
    id: "inspect",
    view: "monitor",
    chapter: "break",
    title: "Open a broken request",
    body: "Pick a red row in the log. The drawer says what the upstream sent and what the app got.",
    target: ["#log .rows .row.hit", "#log .rows .row", "#log"],
    show: [
      { kind: "click", target: "#tab-monitor", fallback: "show-monitor" },
      { kind: "wait", ms: 300 },
      { kind: "click", target: "#log .rows .row.hit", fallback: "pick-broken" },
      { kind: "settle", ms: 4000 },
    ],
    done: (s, entry) =>
      s.picked && s.pickKey !== entry.pickKey && s.view !== "rack" && s.view !== "scenarios",
    doneTarget: ["#details .d-head", "#details"],
    doneText: "The drawer shows what happened to it.",
  },
  {
    id: "device",
    view: "device",
    chapter: "device",
    title: "See the app next to its traffic",
    body: "The Device view runs your app in its own Chromium and records it, next to the log.",
    demoBody: "The Device view runs the demo app as a phone, in its own Chromium.",
    target: ['[data-tour="device-start"]', ".dv-stage", "#tab-device"],
    show: [
      { kind: "click", target: "#tab-device", fallback: "show-device" },
      { kind: "wait", ms: 500 },
      { kind: "click", target: '[data-value="chromium"]', fallback: "use-chromium" },
      { kind: "wait", ms: 400 },
      { kind: "click", target: '[data-tour="device-start"]', fallback: "start-chromium" },
      { kind: "settle", ms: 20000 },
    ],
    done: (s) => s.view === "device" && (!s.chromium || s.browser === "running"),
    doneTarget: [".dv-stage"],
    doneText: "The app runs in the Device view.",
    when: (s) => s.frontend,
  },
  {
    id: "rewind",
    view: "device",
    chapter: "device",
    title: "Rewind to a broken request",
    body: "Pick a red row. The recording jumps to the moment that request came back.",
    target: ["#log .rows .row.hit", "#log .rows .row", "#log"],
    show: [
      { kind: "click", target: "#tab-device", fallback: "show-device" },
      { kind: "wait", ms: 1500 },
      { kind: "click", target: "#log .rows .row.hit", fallback: "pick-broken" },
      { kind: "settle", ms: 4000 },
    ],
    done: (s, entry) => s.view === "device" && s.picked && s.pickKey !== entry.pickKey,
    doneTarget: [".dv-stage"],
    doneText: "The screen shows that moment.",
    when: (s) => s.frontend,
  },
  {
    id: "scenario",
    view: "scenarios",
    chapter: "device",
    title: "Play a scenario",
    body: "A scenario changes the rules over time. Subway tunnel: good signal, 10 s of nothing, then slow 3G.",
    target: ["#tp-play", `[data-tour="scenario-${TUNNEL}"]`, "#tab-scenarios"],
    show: [
      { kind: "click", target: "#tab-scenarios", fallback: "show-scenarios" },
      { kind: "wait", ms: 500 },
      { kind: "click", target: `[data-tour="scenario-${TUNNEL}"]`, fallback: "pick-tunnel" },
      { kind: "wait", ms: 400 },
      { kind: "click", target: "#tp-play", fallback: "play-tunnel" },
      { kind: "call", call: "near-tunnel" },
      { kind: "settle", ms: 5000 },
    ],
    done: (s) => s.playing === TUNNEL,
    doneTarget: [".tl", "#tp-play"],
    doneText: "Playing. The tunnel starts in a few seconds.",
  },
  {
    id: "ci",
    chapter: "ci",
    title: "Run the same thing in CI",
    body: "vulna run plays a scenario around your tests and exits with their code.",
    illustration: "terminal",
  },
  {
    id: "finale",
    chapter: "ci",
    title: "Put Vulna in front of your API",
    body: "Start it with your API's address, and point your app at the proxy.",
    illustration: "finale",
  },
];

/** The steps that apply to this panel, in order. */
export function stepsFor(s: TourSnapshot): Step[] {
  return STEPS.filter((step) => step.when?.(s) ?? true);
}

/** The step's text for this panel. */
export function bodyOf(step: Step, demo: boolean): string {
  return demo && step.demoBody ? step.demoBody : step.body;
}
