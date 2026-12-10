// The Vulna demo app: a list of items, an item page with an order button,
// and a few live numbers. Every API call goes through Vulna's proxy, and
// every way a call can fail has its own state on the page.

/** How long the app waits for an answer before it gives up. */
const PATIENCE_MS = 8000;
/** How often the numbers refresh. */
const STATS_EVERY_MS = 4000;

const ICONS = {
  refresh: ["M20 11a8.1 8.1 0 0 0 -15.5 -2m-.5 -4v4h4", "M4 13a8.1 8.1 0 0 0 15.5 2m.5 4v-4h-4"],
  back: ["M5 12l14 0", "M5 12l6 6", "M5 12l6 -6"],
  alert: [
    "M12 9v4",
    "M10.363 3.591l-8.106 13.534a1.914 1.914 0 0 0 1.636 2.871h16.214a1.914 1.914 0 0 0 1.636 -2.87l-8.106 -13.536a1.914 1.914 0 0 0 -3.274 0",
    "M12 16h.01",
  ],
  clock: ["M3 12a9 9 0 1 0 18 0a9 9 0 0 0 -18 0", "M12 7v5l3 3"],
  offline: [
    "M12 18l.01 0",
    "M9.172 15.172a4 4 0 0 1 5.656 0",
    "M6.343 12.343a7.963 7.963 0 0 1 3.864 -2.14m4.163 .155a7.965 7.965 0 0 1 3.287 2",
    "M3.515 9.515a12 12 0 0 1 3.544 -2.455m3.101 -.92a12 12 0 0 1 10.325 3.374",
    "M3 3l18 18",
  ],
  noImage: [
    "M15 8h.01",
    "M7 3h11a3 3 0 0 1 3 3v11m-.856 3.099a2.991 2.991 0 0 1 -2.144 .901h-12a3 3 0 0 1 -3 -3v-12c0 -.845 .349 -1.608 .91 -2.153",
    "M3 16l5 -5c.928 -.893 2.072 -.893 3 0l5 5",
    "M16.33 12.338c.574 -.054 1.155 .166 1.67 .662l3 3",
    "M3 3l18 18",
  ],
  check: ["M5 12l5 5l10 -10"],
};

const $ = (id) => document.getElementById(id);

/** Builds an element: h("p", { class: "x" }, "text", child). */
function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value == null) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? "" : String(value));
  }
  for (const child of children.flat()) {
    if (child == null || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return el;
}

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.5");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("icon");
  for (const d of ICONS[name]) {
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

function announce(text) {
  $("announce").textContent = text;
}

const money = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
const price = (cents) => (typeof cents === "number" ? money.format(cents / 100) : "n/a");

function duration(ms) {
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`;
}

// ---------- the API ----------

/** Where the API is: Vulna's proxy, on the host this page was opened on. */
async function apiBase() {
  const fromQuery = new URLSearchParams(location.search).get("api");
  if (fromQuery) return fromQuery.replace(/\/$/, "");
  const res = await fetch("/config.json", { cache: "no-store" });
  const { proxy_port: port, proxy_host: proxyHost } = await res.json();
  // A proxy on one address of its own is reached there; one on loopback or
  // on every address, on the host this page was opened on.
  // `location.hostname` keeps an IPv6 address's brackets; the server's doesn't have them.
  const host =
    typeof proxyHost === "string"
      ? proxyHost.includes(":")
        ? `[${proxyHost}]`
        : proxyHost
      : location.hostname;
  return `${location.protocol}//${host}:${port}`;
}

class CallError extends Error {
  /** @param {"http" | "timeout" | "network" | "bad"} kind */
  constructor(kind, status, ms) {
    super(kind);
    this.kind = kind;
    this.status = status;
    this.ms = ms;
  }
}

let base = "";

/**
 * Calls the API and returns `{ body, status, ms }`, or throws a CallError.
 * `onCall` hears about the call either way, for the line under each section.
 */
async function call(method, path, { body, onCall } = {}) {
  const started = performance.now();
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), PATIENCE_MS);
  const report = (status, failed) => {
    const ms = performance.now() - started;
    onCall?.({ method, path, status, ms, failed });
    return ms;
  };
  try {
    let res;
    try {
      res = await fetch(base + path, {
        method,
        signal: abort.signal,
        cache: "no-store",
        headers: body ? { "content-type": "application/json" } : undefined,
        body: body ? JSON.stringify(body) : undefined,
      });
    } catch {
      const timedOut = abort.signal.aborted;
      const ms = report(timedOut ? "no answer" : "failed", true);
      throw new CallError(timedOut ? "timeout" : "network", null, ms);
    }
    if (!res.ok) {
      // An error's body may be anything, or cut off; the status says enough.
      await res.text().catch(() => "");
      const ms = report(res.status, true);
      throw new CallError("http", res.status, ms);
    }
    let data;
    try {
      data = await res.json();
    } catch {
      const ms = report(res.status, true);
      throw new CallError(abort.signal.aborted ? "timeout" : "bad", res.status, ms);
    }
    const ms = report(res.status, false);
    return { body: data, status: res.status, ms };
  } finally {
    clearTimeout(timer);
  }
}

/** The line under a section: what the last call was and how it went. */
function showCall(el) {
  return ({ method, path, status, ms, failed }) => {
    el.replaceChildren(
      h("span", { class: "method" }, method),
      h("span", { class: "path" }, path),
      h("span", { class: failed ? "status broken" : "status" }, status),
      h("span", { class: "ms" }, duration(ms)),
    );
    el.classList.toggle("failed", failed);
  };
}

/** What went wrong, in words, with an icon. */
function trouble(error, what) {
  switch (error.kind) {
    case "timeout":
      return {
        icon: "clock",
        title: `No answer after ${PATIENCE_MS / 1000} s`,
        text: `The ${what} took too long, so the app stopped waiting.`,
      };
    case "network":
      return {
        icon: "offline",
        title: "Can't reach the API",
        text: "The connection failed before any answer came back.",
      };
    case "bad":
      return {
        icon: "alert",
        title: "The answer couldn't be read",
        text: `The ${what} came back in a form the app can't read.`,
      };
    default:
      return {
        icon: "alert",
        title: `The API answered ${error.status}`,
        text: `The ${what} didn't load.`,
      };
  }
}

function problem(error, what, retry) {
  const t = trouble(error, what);
  return h(
    "div",
    { class: "problem frame", role: "alert" },
    icon(t.icon),
    h(
      "div",
      {},
      h("p", { class: "problem-title" }, t.title),
      h("p", { class: "problem-text" }, t.text),
    ),
    h("button", { class: "btn", type: "button", onclick: retry }, icon("refresh"), "Try again"),
  );
}

// ---------- the numbers ----------

/** Seconds as m:ss, or h:mm:ss from an hour on. */
function clock(total) {
  const s = Math.floor(total);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

const stats = { timer: 0, busy: false };

function setNumeral(id, value, format = String) {
  const el = $(id);
  const ok = typeof value === "number" && Number.isFinite(value);
  const text = ok ? format(value) : "n/a";
  el.classList.toggle("junk", !ok);
  el.title = ok ? "" : `Expected a number, got ${JSON.stringify(value)}`;
  if (el.textContent !== text) {
    el.textContent = text;
    el.classList.remove("tick");
    void el.offsetWidth;
    el.classList.add("tick");
  }
}

async function loadStats() {
  if (stats.busy) return;
  stats.busy = true;
  const section = document.querySelector(".stats");
  try {
    const { body } = await call("GET", "/api/stats", { onCall: showCall($("stats-call")) });
    section.classList.remove("stale");
    setNumeral("stat-orders", body?.orders);
    setNumeral("stat-stock", body?.in_stock);
    setNumeral("stat-uptime", body?.uptime_s, clock);
  } catch {
    section.classList.add("stale");
  } finally {
    stats.busy = false;
  }
}

/** Runs `load` again and keeps focus in the view instead of losing it to the page. */
async function retry(load) {
  await load();
  const view = $("view");
  (view.querySelector(".problem button") ?? view.querySelector("h2"))?.focus({
    preventScroll: true,
  });
}

// ---------- the list ----------

function skeletonTiles(n) {
  return h(
    "ul",
    { class: "grid", "aria-hidden": "true" },
    Array.from({ length: n }, () =>
      h(
        "li",
        { class: "tile skeleton" },
        h("div", { class: "art" }),
        h("div", { class: "bar" }),
        h("div", { class: "bar short" }),
      ),
    ),
  );
}

function picture(item, size) {
  const holder = h("div", { class: "art" });
  const img = h("img", {
    src: base + item.image,
    alt: "",
    width: size === "large" ? 480 : 240,
    height: size === "large" ? 360 : 180,
    decoding: "async",
  });
  img.addEventListener("error", () => {
    holder.replaceChildren(
      h("div", { class: "missing" }, icon("noImage"), h("span", {}, "Image missing")),
    );
  });
  holder.append(img);
  return holder;
}

function isItem(item) {
  return item && typeof item.id === "number" && typeof item.name === "string";
}

let listRun = 0;

async function showList() {
  const run = ++listRun;
  const view = $("view");
  const callLine = h("p", { class: "call mono" });
  const body = h("div", { class: "body loading" }, skeletonTiles(6));
  const refresh = h(
    "button",
    { class: "btn quiet", type: "button", onclick: () => showList() },
    icon("refresh"),
    "Refresh",
  );
  view.replaceChildren(
    h("div", { class: "head" }, h("h2", { tabindex: -1 }, "Items"), refresh),
    body,
    callLine,
  );
  view.setAttribute("aria-busy", "true");
  try {
    const { body: data } = await call("GET", "/api/items", { onCall: showCall(callLine) });
    if (run !== listRun) return;
    const items = Array.isArray(data?.items) ? data.items : [];
    const good = items.filter(isItem);
    const tiles = good.map((item, i) =>
      h(
        "li",
        { class: "tile", style: `--i:${i}` },
        h(
          "a",
          { href: `#item/${item.id}`, "aria-label": `${item.name}, ${price(item.price_cents)}` },
          picture(item),
          h("span", { class: "name" }, item.name),
          h("span", { class: "price mono" }, price(item.price_cents)),
        ),
      ),
    );
    body.classList.remove("loading");
    const broken = items.length - good.length;
    body.replaceChildren(
      tiles.length
        ? h("ul", { class: "grid" }, tiles)
        : h("p", { class: "empty" }, "No items came back."),
      ...(broken
        ? [
            h(
              "p",
              { class: "note mono" },
              `${broken} ${broken === 1 ? "item was" : "items were"} left out because their data was broken.`,
            ),
          ]
        : []),
    );
    announce(`${good.length} items loaded.`);
  } catch (error) {
    if (run !== listRun) return;
    body.classList.remove("loading");
    body.replaceChildren(problem(error, "list", () => retry(showList)));
  } finally {
    if (run === listRun) view.removeAttribute("aria-busy");
  }
}

// ---------- one item ----------

async function showItem(id) {
  const run = ++listRun;
  const view = $("view");
  const callLine = h("p", { class: "call mono" });
  const body = h(
    "div",
    { class: "body loading" },
    h(
      "div",
      { class: "detail skeleton", "aria-hidden": "true" },
      h("div", { class: "art" }),
      h("div", { class: "bar" }),
      h("div", { class: "bar short" }),
    ),
  );
  view.replaceChildren(
    h(
      "div",
      { class: "head" },
      h("a", { class: "btn quiet", href: "#" }, icon("back"), "All items"),
    ),
    body,
    callLine,
  );
  view.setAttribute("aria-busy", "true");
  try {
    const { body: item } = await call("GET", `/api/items/${id}`, { onCall: showCall(callLine) });
    if (run !== listRun) return;
    if (!isItem(item)) throw new CallError("bad", 200, 0);
    const orderLine = h("p", { class: "call mono" });
    const outcome = h("div", { class: "outcome", role: "status" });
    const button = h("button", { class: "btn primary", type: "button" }, "Order one");
    button.addEventListener("click", () => order(item, button, outcome, orderLine));
    body.classList.remove("loading");
    body.replaceChildren(
      h(
        "article",
        { class: "detail" },
        picture(item, "large"),
        h(
          "div",
          { class: "info" },
          h("h2", { tabindex: -1 }, item.name),
          h("p", { class: "summary" }, item.summary ?? ""),
          h("p", { class: "price-large" }, price(item.price_cents)),
          h(
            "p",
            { class: "stock mono" },
            typeof item.stock === "number" ? `${item.stock} in stock` : "Stock unknown",
          ),
          button,
          outcome,
          orderLine,
        ),
      ),
    );
    announce(`${item.name} loaded.`);
  } catch (error) {
    if (run !== listRun) return;
    body.classList.remove("loading");
    body.replaceChildren(problem(error, "item", () => retry(() => showItem(id))));
  } finally {
    if (run === listRun) view.removeAttribute("aria-busy");
  }
}

async function order(item, button, outcome, line) {
  button.disabled = true;
  button.textContent = "Ordering";
  outcome.replaceChildren();
  try {
    const { body } = await call("POST", "/api/orders", {
      body: { item_id: item.id, quantity: 1 },
      onCall: showCall(line),
    });
    const number = typeof body?.order === "number" ? ` ${body.order}` : "";
    outcome.replaceChildren(h("p", { class: "done" }, icon("check"), `Order${number} placed.`));
    loadStats();
  } catch (error) {
    const text =
      error.kind === "timeout"
        ? "No answer in time. The order may still have gone through."
        : error.kind === "network"
          ? "The order couldn't be sent. Try again."
          : `The order failed${error.status ? ` (${error.status})` : ""}. Try again.`;
    outcome.replaceChildren(h("p", { class: "failed" }, icon("alert"), text));
  } finally {
    button.disabled = false;
    button.textContent = "Order one";
  }
}

// ---------- start ----------

function route() {
  const match = /^#item\/(\d+)$/.exec(location.hash);
  if (match) showItem(Number(match[1]));
  else showList();
}

async function start() {
  try {
    base = await apiBase();
    $("via").textContent = `via ${new URL(base).host}`;
  } catch {
    $("via").textContent = "proxy not found";
    $("view").replaceChildren(
      problem(new CallError("network", null, 0), "app", () => location.reload()),
    );
    return;
  }
  addEventListener("hashchange", () => {
    route();
    $("view").querySelector("h2, a, button")?.focus({ preventScroll: true });
  });
  route();
  loadStats();
  stats.timer = setInterval(() => {
    if (!document.hidden) loadStats();
  }, STATS_EVERY_MS);
}

start();
