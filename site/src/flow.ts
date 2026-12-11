// The hero's illustration: requests travel from a phone through Vulna to an
// API and back, and each module does its thing to them on the way. The wires,
// the packets and Vulna's particle sphere are drawn on one canvas behind the
// three nodes, which are plain HTML; the phone's screen shows what the app
// made of each answer. A module button repeats that module; pressing it again
// goes back to the round of all of them. It stops off screen, waits for its
// Pause button, and under prefers-reduced-motion it shows one still moment
// per module instead.

type Node = "app" | "vulna" | "api";
type Tone = "ok" | "broken" | "mutated";
type AppState =
  "ok" | "loading" | "slow" | "error" | "mutated" | "offline" | "timeout" | "noanswer";
type ApiState = "idle" | "busy" | "ok" | "silent";
export type ModuleId =
  "pass" | "latency" | "bandwidth" | "error" | "timeout" | "drop" | "offline" | "mutate";

/** One beat of a round trip: a packet moving, resting, or nothing in flight. */
export interface Step {
  ms: number;
  move?: { from: Node; to: Node; stop?: number };
  at?: Node;
  tone?: Tone;
  label?: string;
  short?: string;
  ring?: boolean;
  trickle?: boolean;
  fade?: boolean;
  burst?: boolean;
  app?: AppState;
  api?: ApiState;
  chip?: boolean;
  flash?: Tone;
  wireDown?: boolean;
}

const GET = { label: "GET /api/prints", short: "GET" };
const send: Step = {
  ms: 700,
  move: { from: "app", to: "vulna" },
  ...GET,
  app: "loading",
  api: "idle",
};
const forward: Step = { ms: 600, move: { from: "vulna", to: "api" }, ...GET };
const serve: Step = { ms: 300, at: "api", ...GET, api: "busy" };
const back: Step = {
  ms: 600,
  move: { from: "api", to: "vulna" },
  label: "200 OK",
  short: "200",
  api: "ok",
};
const deliver: Step = {
  ms: 700,
  move: { from: "vulna", to: "app" },
  label: "200 OK",
  short: "200",
};
const rest = (app: AppState, ms = 1500): Step => ({ ms, app });

/** What each module does to one request, as a list of beats. */
export const ACTS: Record<ModuleId, Step[]> = {
  pass: [send, forward, serve, back, deliver, rest("ok")],
  latency: [
    send,
    { ms: 1500, at: "vulna", ring: true, label: "+1500 ms", short: "+1.5 s", chip: true },
    forward,
    serve,
    back,
    deliver,
    rest("ok"),
  ],
  bandwidth: [
    send,
    forward,
    serve,
    back,
    {
      ...deliver,
      ms: 2600,
      trickle: true,
      label: "throttled EDGE",
      short: "EDGE",
      chip: true,
      app: "slow",
    },
    rest("ok"),
  ],
  error: [
    send,
    forward,
    serve,
    back,
    {
      ms: 500,
      at: "vulna",
      tone: "broken",
      label: "500 injected",
      short: "500",
      chip: true,
      flash: "broken",
    },
    { ...deliver, tone: "broken", label: "500", short: "500" },
    rest("error"),
  ],
  timeout: [
    { ...send, api: "silent" },
    { ms: 1800, at: "vulna", ring: true, label: "waiting", short: "wait", chip: true },
    { ...deliver, tone: "broken", label: "504", short: "504", flash: "broken" },
    rest("timeout"),
  ],
  drop: [
    send,
    forward,
    serve,
    back,
    {
      ms: 700,
      at: "vulna",
      tone: "broken",
      fade: true,
      label: "hung",
      short: "hung",
      chip: true,
      flash: "broken",
    },
    { ms: 900, app: "loading" },
    rest("noanswer"),
  ],
  offline: [
    {
      ms: 520,
      move: { from: "app", to: "vulna", stop: 0.6 },
      ...GET,
      app: "loading",
      api: "silent",
      wireDown: true,
      chip: true,
    },
    { ms: 600, burst: true, tone: "broken", wireDown: true, label: "reset", short: "reset" },
    { ...rest("offline", 1600), wireDown: true },
  ],
  mutate: [
    send,
    forward,
    serve,
    back,
    {
      ms: 500,
      at: "vulna",
      tone: "mutated",
      label: "price: null",
      short: "null",
      chip: true,
      flash: "mutated",
    },
    { ...deliver, tone: "mutated" },
    rest("mutated"),
  ],
};

/** How each module's chip reads: slowed in cyan, broken in red-orange, corrupted in lime. */
const TONE: Record<ModuleId, "slowed" | "broken" | "mutated"> = {
  pass: "slowed",
  latency: "slowed",
  bandwidth: "slowed",
  error: "broken",
  timeout: "broken",
  drop: "broken",
  offline: "broken",
  mutate: "mutated",
};

/** The round the illustration plays when no module is picked. */
export const ROUND: ModuleId[] = [
  "pass",
  "latency",
  "error",
  "mutate",
  "offline",
  "bandwidth",
  "timeout",
  "drop",
];

/** Where a module's act is at a moment: the beat, and how far through it. */
export function stepAt(act: readonly Step[], ms: number): { index: number; progress: number } {
  let left = ms;
  for (let i = 0; i < act.length; i++) {
    const step = act[i];
    if (!step) break;
    if (left < step.ms) return { index: i, progress: left / step.ms };
    left -= step.ms;
  }
  return { index: act.length, progress: 0 };
}

export const actLength = (act: readonly Step[]) => act.reduce((sum, s) => sum + s.ms, 0);

/** The beat a still picture of a module shows: the one where it acts. */
export function stillStep(act: readonly Step[]): number {
  const i = act.findIndex((s) => s.chip === true);
  return i === -1 ? act.length - 2 : i;
}

interface Point {
  x: number;
  y: number;
}

interface Colors {
  wire: string;
  flow: string;
  ok: string;
  broken: string;
  mutated: string;
  text: string;
  brokenText: string;
  mutatedText: string;
  font: string;
}

const ease = (t: number) => 1 - Math.pow(1 - t, 3);
const inOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);

/** Points spread evenly over a sphere. */
function fibonacci(n: number): [number, number, number][] {
  const out: [number, number, number][] = [];
  const golden = Math.PI * (3 - Math.sqrt(5));
  for (let i = 0; i < n; i++) {
    const y = 1 - (i / (n - 1)) * 2;
    const r = Math.sqrt(1 - y * y);
    out.push([Math.cos(golden * i) * r, y, Math.sin(golden * i) * r]);
  }
  return out;
}

export function mountFlow(root: HTMLElement): void {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const canvas = root.querySelector<HTMLCanvasElement>(".flow-canvas");
  const stage = root.querySelector<HTMLElement>(".flow-stage");
  const phone = root.querySelector<HTMLElement>("[data-app]");
  const api = root.querySelector<HTMLElement>("[data-api]");
  const chip = root.querySelector<HTMLElement>("[data-flow-chip]");
  const slot = root.querySelector<HTMLElement>(".sphere-slot");
  const toggle = root.querySelector<HTMLButtonElement>("[data-flow-toggle]");
  const buttons = [...root.querySelectorAll<HTMLButtonElement>("[data-module]")];
  const ctx = canvas?.getContext("2d");
  if (!canvas || !stage || !phone || !api || !chip || !slot || !ctx) return;

  const css = getComputedStyle(root);
  const get = (name: string) => css.getPropertyValue(name).trim();
  const colors: Colors = {
    wire: get("--line-3"),
    flow: get("--accent-mid"),
    ok: get("--accent"),
    broken: get("--danger"),
    mutated: get("--lime"),
    text: get("--fg-2"),
    brokenText: get("--danger-text"),
    mutatedText: get("--lime-text"),
    font: `11px ${get("--font-mono")}`,
  };
  const dots = fibonacci(420);

  let width = 0;
  let height = 0;
  let anchors: Record<Node, Point> = {
    app: { x: 0, y: 0 },
    vulna: { x: 0, y: 0 },
    api: { x: 0, y: 0 },
  };
  let radius = 40;
  let compact = false;

  const measure = () => {
    const box = stage.getBoundingClientRect();
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    width = box.width;
    height = box.height;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const rel = (el: Element, side: "left" | "right" | "center") => {
      const r = el.getBoundingClientRect();
      const x = side === "left" ? r.left : side === "right" ? r.right : r.left + r.width / 2;
      return { x: x - box.left, y: r.top + r.height / 2 - box.top };
    };
    const s = slot.getBoundingClientRect();
    radius = Math.min(s.width, s.height) / 2;
    anchors = {
      app: rel(phone, "right"),
      vulna: rel(slot, "center"),
      api: rel(api, "left"),
    };
    compact = anchors.vulna.x - anchors.app.x - radius < 130;
  };

  /** Where a wire meets a node: the phone's and the API's edges, the sphere's rim. */
  const end = (from: Node, to: Node): [Point, Point] => {
    const a = anchors[from];
    const b = anchors[to];
    const dir = Math.sign(b.x - a.x) || 1;
    const start = from === "vulna" ? { x: a.x + dir * radius * 0.92, y: a.y } : a;
    const stop = to === "vulna" ? { x: b.x - dir * radius * 0.92, y: b.y } : b;
    return [start, stop];
  };
  const along = (from: Node, to: Node, t: number): Point => {
    const [a, b] = end(from, to);
    return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
  };

  // What's playing.
  let pinned: ModuleId | null = null;
  let round = 0;
  let current: ModuleId = ROUND[0] ?? "pass";
  let at = 0;
  let spin = 0;
  let flash: { tone: Tone; left: number } | null = null;
  let lastIndex = -1;
  let playing = !reduced.matches;
  let onScreen = false;
  let frame = 0;
  let last: number | null = null;

  const toneColor = (tone: Tone | undefined) =>
    tone === "broken" ? colors.broken : tone === "mutated" ? colors.mutated : colors.ok;
  const toneText = (tone: Tone | undefined) =>
    tone === "broken" ? colors.brokenText : tone === "mutated" ? colors.mutatedText : colors.text;

  const setChip = (on: boolean) => {
    const button = buttons.find((b) => b.dataset["module"] === current);
    chip.dataset["on"] = String(on && current !== "pass");
    chip.dataset["tone"] = TONE[current];
    if (!on || !button) return;
    const icon = button.querySelector("svg")?.outerHTML ?? "";
    const name = button.querySelector(".name")?.textContent ?? "";
    chip.innerHTML = `${icon}<span>${name}</span>`;
  };

  /** The nodes' HTML follows the beat that just started. */
  const enter = (step: Step | undefined) => {
    if (!step) return;
    if (step.app) phone.dataset["app"] = step.app;
    if (step.api) api.dataset["api"] = step.api;
    if (step.chip) setChip(true);
    if (step.flash) flash = { tone: step.flash, left: 1 };
  };

  const startAct = (id: ModuleId) => {
    current = id;
    at = 0;
    lastIndex = -1;
    setChip(false);
    phone.dataset["app"] = "ok";
    api.dataset["api"] = "idle";
    for (const b of buttons) b.dataset["current"] = String(b.dataset["module"] === id);
  };

  const nextAct = () => {
    if (pinned) {
      startAct(pinned);
      return;
    }
    round = (round + 1) % ROUND.length;
    startAct(ROUND[round] ?? "pass");
  };

  const drawSphere = (c: Point) => {
    const tilt = 0.38;
    const cosT = Math.cos(tilt);
    const sinT = Math.sin(tilt);
    const cosS = Math.cos(spin);
    const sinS = Math.sin(spin);
    const glow = ctx.createRadialGradient(c.x, c.y, 0, c.x, c.y, radius * 0.9);
    glow.addColorStop(0, "rgb(114 230 238 / 0.28)");
    glow.addColorStop(1, "rgb(114 230 238 / 0)");
    ctx.fillStyle = glow;
    ctx.beginPath();
    ctx.arc(c.x, c.y, radius * 0.9, 0, Math.PI * 2);
    ctx.fill();
    const tint = flash ? toneColor(flash.tone) : null;
    for (const [x0, y0, z0] of dots) {
      const x = x0 * cosS + z0 * sinS;
      const z1 = -x0 * sinS + z0 * cosS;
      const y = y0 * cosT - z1 * sinT;
      const z = y0 * sinT + z1 * cosT;
      const depth = (z + 1) / 2;
      const size = 0.8 + depth * 1.4;
      ctx.globalAlpha = 0.14 + depth * 0.76;
      ctx.fillStyle = tint && flash && Math.random() < flash.left ? tint : colors.ok;
      ctx.fillRect(c.x + x * radius - size / 2, c.y + y * radius - size / 2, size, size);
    }
    ctx.globalAlpha = 1;
    ctx.fillStyle = "rgb(216 251 255 / 0.9)";
    ctx.beginPath();
    ctx.arc(c.x, c.y, Math.max(2, radius * 0.06), 0, Math.PI * 2);
    ctx.fill();
  };

  const drawWire = (from: Node, to: Node, down: boolean) => {
    const [a, b] = end(from, to);
    ctx.lineWidth = 1;
    ctx.strokeStyle = down ? colors.broken : colors.wire;
    ctx.setLineDash(down ? [3, 5] : []);
    ctx.globalAlpha = down ? 0.8 : 1;
    ctx.beginPath();
    ctx.moveTo(a.x, a.y);
    ctx.lineTo(b.x, b.y);
    ctx.stroke();
    if (!down) {
      // Traffic: dashes drifting along the wire.
      ctx.strokeStyle = colors.flow;
      ctx.globalAlpha = 0.5;
      ctx.setLineDash([2, 10]);
      ctx.lineDashOffset = -spin * 60;
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }
    ctx.setLineDash([]);
    ctx.globalAlpha = 1;
  };

  /** A packet's label, kept between the nodes so none of it hides behind them. */
  const drawLabel = (p: Point, step: Step, lift = 12) => {
    const text = compact ? (step.short ?? step.label) : step.label;
    if (!text) return;
    ctx.font = colors.font;
    ctx.textAlign = "center";
    ctx.textBaseline = "bottom";
    ctx.fillStyle = toneText(step.tone);
    const half = ctx.measureText(text).width / 2 + 4;
    const [left] = end("app", "vulna");
    const [, right] = end("vulna", "api");
    const x = Math.min(Math.max(p.x, left.x + half), right.x - half);
    ctx.fillText(text, x, p.y - lift);
  };

  const drawPacket = (p: Point, tone: Tone | undefined, alpha = 1, r = 4.5) => {
    ctx.globalAlpha = alpha;
    ctx.fillStyle = toneColor(tone);
    ctx.shadowColor = toneColor(tone);
    ctx.shadowBlur = 14;
    ctx.beginPath();
    ctx.arc(p.x, p.y, r, 0, Math.PI * 2);
    ctx.fill();
    ctx.shadowBlur = 0;
    ctx.globalAlpha = 1;
  };

  const drawStep = (step: Step, t: number) => {
    if (step.move) {
      const { from, to, stop } = step.move;
      const reach = stop ?? 1;
      const k = step.trickle ? t : inOut(t);
      const p = along(from, to, k * reach);
      if (step.trickle) {
        // A slow download: a thin stream of bytes behind the packet.
        for (let i = 1; i <= 7; i++) {
          const q = along(from, to, Math.max(0, k - i * 0.035));
          drawPacket(q, step.tone, 0.5 - i * 0.06, 1.6);
        }
        drawPacket(p, step.tone, 1, 3);
      } else {
        const tail = along(from, to, Math.max(0, k * reach - 0.08));
        const grad = ctx.createLinearGradient(tail.x, tail.y, p.x, p.y);
        grad.addColorStop(0, "transparent");
        grad.addColorStop(1, toneColor(step.tone));
        ctx.strokeStyle = grad;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(tail.x, tail.y);
        ctx.lineTo(p.x, p.y);
        ctx.stroke();
        drawPacket(p, step.tone);
      }
      drawLabel(p, step);
      return;
    }
    if (step.burst) {
      // Offline: the request breaks apart where the network went down.
      const p = along("app", "vulna", 0.6);
      const k = ease(t);
      for (let i = 0; i < 9; i++) {
        const angle = (i / 9) * Math.PI * 2;
        drawPacket(
          { x: p.x + Math.cos(angle) * k * 22, y: p.y + Math.sin(angle) * k * 22 },
          "broken",
          1 - k,
          2,
        );
      }
      drawLabel(p, step);
      return;
    }
    if (step.at) {
      const c = anchors[step.at];
      const p =
        step.at === "vulna"
          ? { x: c.x, y: c.y - radius - 4 }
          : step.at === "api"
            ? { x: c.x + 6, y: c.y }
            : c;
      if (step.ring) {
        ctx.lineWidth = 1.5;
        ctx.strokeStyle = colors.wire;
        ctx.beginPath();
        ctx.arc(p.x, p.y, 11, 0, Math.PI * 2);
        ctx.stroke();
        ctx.strokeStyle = colors.ok;
        ctx.beginPath();
        ctx.arc(p.x, p.y, 11, -Math.PI / 2, -Math.PI / 2 + t * Math.PI * 2);
        ctx.stroke();
      }
      if (step.fade) {
        // Drop: the answer is cut off and goes nowhere.
        drawPacket(p, step.tone, 1 - ease(t));
        ctx.strokeStyle = colors.broken;
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(p.x - 8, p.y + 8);
        ctx.lineTo(p.x + 8, p.y - 8);
        ctx.stroke();
      } else {
        drawPacket(p, step.tone);
      }
      if (step.at !== "api") drawLabel(p, step, 16);
    }
  };

  const draw = () => {
    ctx.clearRect(0, 0, width, height);
    const act = ACTS[current];
    const { index, progress } = stepAt(act, at);
    const step = act[index];
    const down = step?.wireDown === true;
    drawWire("app", "vulna", down);
    drawWire("vulna", "api", false);
    drawSphere(anchors.vulna);
    if (step) {
      drawStep(step, progress);
      if (step.app === "slow") phone.style.setProperty("--p", progress.toFixed(3));
    }
  };

  const tick = (now: number) => {
    frame = 0;
    const dt = last === null ? 0 : Math.min(64, now - last);
    last = now;
    at += dt;
    spin += dt * 0.00035;
    if (flash) {
      flash.left -= dt / 700;
      if (flash.left <= 0) flash = null;
    }
    const act = ACTS[current];
    const { index } = stepAt(act, at);
    if (index !== lastIndex) {
      for (let i = lastIndex + 1; i <= index; i++) enter(act[i]);
      lastIndex = index;
    }
    if (at >= actLength(act)) nextAct();
    draw();
    run();
  };

  function run() {
    if (frame === 0 && playing && onScreen && document.visibilityState === "visible") {
      frame = requestAnimationFrame(tick);
    }
  }

  const halt = () => {
    cancelAnimationFrame(frame);
    frame = 0;
    last = null;
  };

  /** A still picture of a module at the moment it acts. */
  const still = (id: ModuleId) => {
    startAct(id);
    const act = ACTS[id];
    const index = stillStep(act);
    for (let i = 0; i <= index; i++) enter(act[i]);
    const end = act.slice(index + 1).find((s) => s.app)?.app;
    if (end && end !== "loading") phone.dataset["app"] = end;
    lastIndex = index;
    at = act.slice(0, index).reduce((sum, s) => sum + s.ms, 0) + (act[index]?.ms ?? 0) * 0.6;
    flash = null;
    draw();
  };

  const setPlaying = (value: boolean) => {
    playing = value;
    if (toggle) {
      toggle.dataset["state"] = value ? "playing" : "paused";
      toggle.setAttribute("aria-label", `${value ? "Pause" : "Play"} the illustration`);
    }
    if (value) run();
    else halt();
  };

  for (const button of buttons) {
    button.addEventListener("click", () => {
      const id = button.dataset["module"] as ModuleId;
      pinned = pinned === id ? null : id;
      for (const b of buttons)
        b.setAttribute("aria-pressed", String(b.dataset["module"] === pinned));
      if (pinned === null) round = Math.max(0, ROUND.indexOf(id));
      if (playing) startAct(pinned ?? id);
      else still(pinned ?? id);
    });
  }

  toggle?.addEventListener("click", () => {
    setPlaying(!playing);
  });

  new ResizeObserver(() => {
    measure();
    draw();
  }).observe(stage);

  new IntersectionObserver(
    ([entry]) => {
      onScreen = entry?.isIntersecting ?? false;
      if (onScreen) run();
      else halt();
    },
    { threshold: 0.15 },
  ).observe(root);

  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") run();
    else halt();
  });

  reduced.addEventListener("change", () => {
    setPlaying(!reduced.matches);
    if (reduced.matches) still(current);
  });

  measure();
  if (playing) startAct(current);
  else still("error");
  setPlaying(playing);
}
