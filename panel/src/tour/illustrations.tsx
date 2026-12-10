/**
 * The pictures on the tour's cards: traffic flowing through Vulna, where an
 * app points its API calls, and a CI run typing itself out. All of them hold
 * still when motion is off (the CSS and `reducedMotion()` both see to it).
 */
import {
  IconBrandAndroid,
  IconBrandApple,
  IconBrowser,
  IconCheck,
  IconCopy,
  IconDeviceMobile,
  IconExternalLink,
  IconServer,
  IconWifi,
} from "@tabler/icons-solidjs";
import { createEffect, createSignal, For, on, onCleanup, onMount, Show, type JSX } from "solid-js";
import { Dynamic } from "solid-js/web";
import { reducedMotion } from "../lib/motion";
import type { Icon } from "../components/ui/StatusChip";
import { VulnaMark } from "../components/ui/VulnaMark";

const DOCS = "https://github.com/MF-DEEV/vulna/blob/main/docs";

/** The clipboard is there on secure pages only, such as localhost. */
const canCopy = typeof navigator !== "undefined" && "clipboard" in navigator;

/** A line of code with a copy button. */
export function CopyLine(props: { text: string; label: string; block?: boolean }) {
  const [copied, setCopied] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => {
    clearTimeout(timer);
  });
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(props.text);
      setCopied(true);
      clearTimeout(timer);
      timer = setTimeout(() => setCopied(false), 1600);
    } catch {
      // Refused (no focus, no permission): the text is there to select.
    }
  };
  return (
    <div class="tour-code" classList={{ block: props.block === true }}>
      {/* Focusable, so a long line can be scrolled from the keyboard. */}
      <code tabIndex={0} role="region" aria-label={props.label.replace(/^the /, "")}>
        {props.text}
      </code>
      <Show when={canCopy}>
        <button type="button" class="icon-btn tour-copy" onClick={() => void copy()}>
          <Show
            when={copied()}
            fallback={<IconCopy size={15} strokeWidth={1.5} aria-hidden="true" />}
          >
            <IconCheck size={15} strokeWidth={1.8} aria-hidden="true" />
          </Show>
          <span class="sr-only">{copied() ? "Copied" : `Copy ${props.label}`}</span>
        </button>
      </Show>
    </div>
  );
}

/** App, Vulna and the API, with requests flowing and one in a few broken. */
export function FlowDiagram() {
  const node = (icon: Icon, label: string, cls = "") => (
    <div class={`tour-node ${cls}`}>
      <Dynamic component={icon} size={20} strokeWidth={1.4} aria-hidden="true" />
      <span>{label}</span>
    </div>
  );
  return (
    <div
      class="tour-flow"
      role="img"
      aria-label="Your app calls Vulna, Vulna calls the API, and breaks some of the calls on the way"
    >
      {node(IconDeviceMobile, "your app")}
      <div class="tour-wire in" aria-hidden="true">
        <i class="pk" style={{ "--d": "0s" }} />
        <i class="pk" style={{ "--d": "0.8s" }} />
        <i class="pk broken" style={{ "--d": "1.6s" }} />
      </div>
      {node(VulnaMark, "vulna", "vulna")}
      <div class="tour-wire out" aria-hidden="true">
        <i class="pk" style={{ "--d": "0.4s" }} />
        <i class="pk" style={{ "--d": "1.2s" }} />
      </div>
      {node(IconServer, "your API")}
    </div>
  );
}

interface Target {
  id: string;
  label: string;
  icon: Icon;
  /** What to set the app's API address to, and what the copy button says it copies. */
  code: (proxy: Proxy) => string;
  copies: string;
  hint: (proxy: Proxy) => string;
}

interface Proxy {
  url: string;
  port: string;
}

const TARGETS: readonly Target[] = [
  {
    id: "web",
    label: "Web",
    icon: IconBrowser,
    code: (p) => `VITE_API_URL=${p.url}`,
    copies: "the variable",
    hint: () =>
      "Or the variable your app reads its API address from. A dev-server proxy works too.",
  },
  {
    id: "android",
    label: "Android",
    icon: IconBrandAndroid,
    code: (p) => `http://10.0.2.2:${p.port}`,
    copies: "the address",
    hint: (p) =>
      `10.0.2.2 is how the emulator reaches your computer. Or run adb reverse tcp:${p.port} tcp:${p.port} and use localhost.`,
  },
  {
    id: "ios",
    label: "iOS Simulator",
    icon: IconBrandApple,
    code: (p) => `http://localhost:${p.port}`,
    copies: "the address",
    hint: () => "The Simulator shares your Mac's network, so localhost works as it is.",
  },
  {
    id: "wifi",
    label: "Phone on Wi-Fi",
    icon: IconWifi,
    code: () => "vulna --target http://localhost:3000 --host 0.0.0.0",
    copies: "the command",
    hint: (p) => `Then point the app at http://<your computer's address>:${p.port}.`,
  },
];

function proxyOf(url: string | null): Proxy {
  try {
    const u = new URL(url ?? "http://localhost:8080");
    return { url: `${u.protocol}//${u.host}`, port: u.port || "80" };
  } catch {
    return { url: "http://localhost:8080", port: "8080" };
  }
}

/** Where to point the app, for a browser, an emulator, a simulator or a phone. */
export function ConnectTabs(props: { proxyUrl: string | null }) {
  const [tab, setTab] = createSignal("web");
  const proxy = () => proxyOf(props.proxyUrl);
  const current = () => TARGETS.find((t) => t.id === tab()) ?? TARGETS[0];
  let list!: HTMLDivElement;
  const onKey = (ev: KeyboardEvent) => {
    const delta = ev.key === "ArrowRight" ? 1 : ev.key === "ArrowLeft" ? -1 : 0;
    if (delta === 0) return;
    ev.preventDefault();
    const i = TARGETS.findIndex((t) => t.id === tab());
    const next = TARGETS[(i + delta + TARGETS.length) % TARGETS.length];
    if (!next) return;
    setTab(next.id);
    list.querySelector<HTMLElement>(`#tour-tab-${next.id}`)?.focus();
  };
  return (
    <div class="tour-connect">
      <div
        class="tour-tabs"
        role="tablist"
        aria-label="Where your app runs"
        ref={list}
        onKeyDown={onKey}
      >
        <For each={TARGETS}>
          {(t) => (
            <button
              type="button"
              role="tab"
              id={`tour-tab-${t.id}`}
              aria-selected={tab() === t.id}
              aria-controls="tour-tabpanel"
              tabIndex={tab() === t.id ? 0 : -1}
              onClick={() => setTab(t.id)}
            >
              <Dynamic component={t.icon} size={16} strokeWidth={1.5} aria-hidden="true" />
              {t.label}
            </button>
          )}
        </For>
      </div>
      <Show when={current()}>
        {(t) => (
          <div
            class="tour-tabpanel"
            id="tour-tabpanel"
            role="tabpanel"
            aria-labelledby={`tour-tab-${t().id}`}
          >
            <div class="tour-route" aria-hidden="true">
              <Dynamic component={t().icon} size={18} strokeWidth={1.4} />
              <span class="tour-route-line" />
              <VulnaMark size={18} />
              <span class="mono">{proxy().url.replace(/^https?:\/\//, "")}</span>
            </div>
            <CopyLine text={t().code(proxy())} label={t().copies} />
            <p class="tour-hint">{t().hint(proxy())}</p>
          </div>
        )}
      </Show>
    </div>
  );
}

const RUN = "vulna run --scenario preset:subway-tunnel -- npx playwright test";
const OUTPUT: readonly { text: string; tone?: "ok" | "dim" | "broken" }[] = [
  { text: "vulna: ready, playing preset:subway-tunnel", tone: "dim" },
  { text: "  ok  catalogue loads", tone: "ok" },
  { text: "  ok  shows the offline banner in the tunnel", tone: "ok" },
  { text: "  ok  retries the order after the tunnel", tone: "ok" },
  { text: "vulna: 214 requests, 61 disturbed, 12 failed", tone: "dim" },
];

const SNIPPETS = [
  {
    id: "playwright",
    label: "Playwright",
    code: `import { expect, test } from "@vulna/playwright";

test("the list shows an error on a 500", async ({ page, vulna }) => {
  await vulna.arm();
  await vulna.enableRule("items-500");
  await page.goto("/");
  await expect(page.getByText("The API answered 500")).toBeVisible();
});`,
    doc: `${DOCS}/test-helpers.md#playwright`,
    docLabel: "Test helpers",
  },
  {
    id: "actions",
    label: "GitHub Actions",
    code: `- name: Tests on a flaky mobile network
  run: >
    vulna run --target http://localhost:3000
    --scenario preset:flaky-mobile --loop
    --report vulna-report/report.md
    -- npx playwright test`,
    doc: `${DOCS}/ci.md`,
    docLabel: "CI guide",
  },
] as const;

/** A terminal that types a `vulna run`, prints the tests and an exit code. */
export function CiTerminal() {
  const [typed, setTyped] = createSignal(reducedMotion() ? RUN.length : 0);
  const [lines, setLines] = createSignal(reducedMotion() ? OUTPUT.length : 0);
  const [exited, setExited] = createSignal(reducedMotion());
  const [snippet, setSnippet] = createSignal<string>("playwright");
  const timers: ReturnType<typeof setTimeout>[] = [];
  const play = () => {
    timers.splice(0).forEach(clearTimeout);
    if (reducedMotion()) {
      setTyped(RUN.length);
      setLines(OUTPUT.length);
      setExited(true);
      return;
    }
    setTyped(0);
    setLines(0);
    setExited(false);
    let at = 250;
    for (let i = 1; i <= RUN.length; i++) {
      at += 22 + (RUN[i - 1] === " " ? 40 : 0);
      timers.push(setTimeout(() => setTyped(i), at));
    }
    at += 350;
    for (let i = 1; i <= OUTPUT.length; i++) {
      at += i === 1 ? 300 : 520;
      timers.push(setTimeout(() => setLines(i), at));
    }
    timers.push(setTimeout(() => setExited(true), at + 450));
  };
  onMount(play);
  // Motion paused halfway (⌘K, or the system setting): show the whole run at once.
  createEffect(
    on(
      reducedMotion,
      (off) => {
        if (off) play();
      },
      { defer: true },
    ),
  );
  onCleanup(() => {
    timers.forEach(clearTimeout);
  });
  const current = () => SNIPPETS.find((s) => s.id === snippet()) ?? SNIPPETS[0];
  return (
    <div class="tour-ci">
      <div class="tour-term">
        <div class="tour-term-head">
          <span class="lbl" aria-hidden="true">
            terminal
          </span>
          <button type="button" class="tour-replay" onClick={play}>
            Replay
          </button>
        </div>
        <pre
          role="img"
          aria-label={`A terminal running ${RUN}. The tests pass, and it exits with 0.`}
        >
          <span class="prompt">$ </span>
          {RUN.slice(0, typed())}
          <Show when={typed() < RUN.length}>
            <span class="caret" />
          </Show>
          <For each={OUTPUT.slice(0, lines())}>
            {(line) => (
              <>
                {"\n"}
                <span class={line.tone ?? ""}>{line.text}</span>
              </>
            )}
          </For>
          <Show when={exited()}>
            {"\n"}
            <span class="exit">exit 0</span>
          </Show>
        </pre>
      </div>
      <div class="tour-snip">
        <div class="tour-tabs small" role="tablist" aria-label="Examples">
          <For each={SNIPPETS}>
            {(s) => (
              <button
                type="button"
                role="tab"
                id={`tour-snip-${s.id}`}
                aria-selected={snippet() === s.id}
                aria-controls="tour-snip-panel"
                tabIndex={snippet() === s.id ? 0 : -1}
                onClick={() => setSnippet(s.id)}
                onKeyDown={(ev) => {
                  if (ev.key !== "ArrowRight" && ev.key !== "ArrowLeft") return;
                  ev.preventDefault();
                  const other = SNIPPETS.find((x) => x.id !== s.id);
                  if (!other) return;
                  setSnippet(other.id);
                  document.getElementById(`tour-snip-${other.id}`)?.focus();
                }}
              >
                {s.label}
              </button>
            )}
          </For>
        </div>
        <div id="tour-snip-panel" role="tabpanel" aria-labelledby={`tour-snip-${current().id}`}>
          <CopyLine text={current().code} label={`the ${current().label} example`} block />
          <a class="tour-doc" href={current().doc} target="_blank" rel="noreferrer">
            {current().docLabel}
            <IconExternalLink size={14} strokeWidth={1.5} aria-hidden="true" />
          </a>
        </div>
      </div>
    </div>
  );
}

/** The last card: the command for your own app, and the proxy to call. */
export function Finale(props: { proxyUrl: string | null; children?: JSX.Element }) {
  const proxy = () => proxyOf(props.proxyUrl);
  return (
    <div class="tour-finale">
      <CopyLine text="vulna --target http://localhost:3000" label="the command" />
      <p class="tour-hint">
        Put your API's address in place of localhost:3000, and point your app at{" "}
        <span class="mono">{proxy().url}</span>.
      </p>
      {props.children}
      <a class="tour-doc" href={`${DOCS}/getting-started.md`} target="_blank" rel="noreferrer">
        Getting started
        <IconExternalLink size={14} strokeWidth={1.5} aria-hidden="true" />
      </a>
    </div>
  );
}
