# Vulna: project plan

Name: **Vulna** (an app failure simulator). The working name used to be "Chaos"; the original mockup still carried that label, and the copy in `docs/mockup/` has been renamed.

> This file is the starting point for building the project. It records what has been agreed and why. Anything marked as open has to be settled with Dawid before it is implemented.

## 1. Idea

You test how your app behaves on a slow connection, with a broken API, with bad data or when the connection drops. You control all of it from one panel.

Vulna sits between the app and its API as a local proxy and breaks traffic on demand. The app does not need to know about it: you only change the API address to the proxy address.

## 2. Assumptions

- **Audience:** an open-source product for developers, not an internal tool.
- **Platforms of the apps under test:** web and mobile (e.g. Next.js, Expo/React Native), simulator, emulator and physical phone.
- **Form:** reverse proxy + web panel in one process, started from a CLI.
- **Scale:** a long project (core, panel, data corruption, scenarios, CI, device preview, launch).
- **What sets it apart from the competition:** every kind of disturbance in one simple panel, scenarios, and later a preview of the app's screen synchronized with the traffic.

Competition we position against: Toxiproxy (network only, no panel), Charles and Proxyman (heavy, MITM), MSW (mocks, not chaos), DevTools throttling (web only, speed only), Gremlin and Steadybit (infrastructure-level chaos, not application-level).

## 3. What it looks like for the user

```
npx vulna --target https://api.myapp.com
→ proxy:  http://localhost:8080
→ panel:  http://localhost:8090
```

The user changes `API_URL` in the app to the proxy address, opens the panel and breaks traffic. Configuration lives in `vulna.toml` in the app's repo, so the whole team shares the same rules and scenarios.

Mobile:
- the Android emulator sees the host at `10.0.2.2` (the Device view's Android mirror gives a USB phone or an emulator the proxy and the frontend as its own `localhost` instead, through `adb reverse`); the iOS Simulator shares the Mac's network, so `localhost` works there as it is,
- a physical phone needs the computer's LAN IP address, and the panel shows it together with a QR code.

## 4. What can be broken (disturbance modules)

| Module | What it does |
|---|---|
| **Latency** | adds a delay with jitter |
| **Bandwidth** | throttles transfer according to a profile (EDGE, 3G, 4G, Wi-Fi, or custom rates), with the profile's round trip |
| **Error** | replaces the response with a 500/502/503/429/401 |
| **Timeout** | holds the response until a limit, then answers 504 |
| **Drop** | cuts the connection in the middle of the body, before the headers, or hangs the socket |
| **Mutate** | corrupts JSON: null instead of a value, wrong type, missing key, empty array, very long strings, odd characters |
| **Offline** | resets the connection of matching requests; on every request, resets all connections, new and open |

Every module has:
- matching (method, path as a glob, optionally a header),
- a probability in %,
- an on/off switch.

**Scenarios** are presets and sequences over time, e.g. "Subway tunnel" (30 s OK, 10 s offline, 20 s 3G), "Black Friday" (slow + 429), "Bad deploy" (503s while restarting, then random 502s). A scenario lays blocks out on network, API and data tracks; each block turns on a disturbance of its own or Rack rules by id for a span of time.

## 5. Architecture

Four blocks in one process:

1. **Proxy:** HTTP reverse proxy, passes WebSockets and SSE through, handles several upstreams at once (API, auth, CDN).
2. **Rule engine:** request matching and the disturbance pipeline. Each disturbance is a separate, composable layer.
3. **Control API:** REST + WebSocket. Used by the panel, the CLI and E2E tests.
4. **Panel:** a web app served from the same process (assets embedded in the binary).

Data:
- a live log in a fixed-size ring buffer, broadcast to the panel,
- session export to HAR, so it can be opened in DevTools or Charles,
- configuration in a file in the user's repo.

Out of scope for v1: HTTPS to external APIs via MITM with a custom certificate.

## 6. Stack

Goal: performance and precise control over the byte stream instead of the usual stack.

| Layer | Choice | Why |
|---|---|---|
| Proxy core | **Rust + tokio + hyper 1.x** | full control over the stream (byte-by-byte throttling, cutting the body mid-way), no GC, so the proxy does not add delays of its own |
| Disturbances | **tower** layers (`Layer`) | each disturbance is a separate block; a new module does not touch the core |
| TCP-level chaos | raw `tokio::net` | connection reset, hung socket, sending in chunks |
| TLS | **rustls** | no OpenSSL, clean builds on every platform |
| Rule matching | **matchit** / **globset** | fast routing with hundreds of rules |
| JSON mutations | **serde_json** + a custom fuzzer, tests in **proptest** | property-based tests make sure the mutator cannot crash the proxy itself |
| Control API | **axum** + WebSocket | same ecosystem as hyper, one process |
| Rust → TS types | **ts-rs** | the panel and the core share types |
| Panel | **SolidJS** + TanStack Virtual | reactivity without a virtual DOM, so a log with thousands of requests per second does not choke the UI |
| Traffic chart | **uPlot** (canvas) | thousands of points per second |
| UI components | Kobalte or Ark UI, Motion, Lucide icons | library-first approach |
| Plugins (later) | **WASM via Extism** | custom disturbances in any language, run in a sandbox |
| Distribution | **cargo-dist** + rust-embed | a single binary with the panel inside, Homebrew, installer, npm package (`npx` works), Docker image |

Rejected:
- **Pingora:** excellent, but built for large reverse proxies on Linux; macOS and Windows support is weaker there.
- **Go:** faster to write, but it has a GC and gives less control over the stream. Toxiproxy is written in Go, so it would be harder to stand out.
- **Zig:** the HTTP/TLS ecosystem is too young.
- **Node/Bun:** good for a prototype, weaker at precise throttling and high traffic.

Cost: async Rust (lifetimes, `Pin`, tower types) has a steep learning curve. Phase 1 will take longer than in TS; it pays off later.

Proposed repo layout:

```
vulna/
  crates/
    vulna-core/     rule engine, disturbance modules, types
    vulna-proxy/    HTTP/TCP layer
    vulna-api/      control API (axum, WS)
    vulna-device/   Device view: Chromium over CDP, Android over scrcpy, iOS Simulator screenshots, screen recording
    vulna-cli/      binary, CLI, embedded panel, `vulna run`
  panel/            SolidJS + Vite
  packages/         TypeScript client, Playwright and Detox helpers (bun workspace)
  examples/         test shop to break (the end-to-end tests and recordings)
  site/             landing page, hosted at https://vulna.vercel.app
  docs/
```

## 7. Panel: layout

The layout is accepted based on the mockup `docs/mockup/index.html` (open it in a browser; the traffic is simulated). From the mockup we take the layout and behaviour, not the final look. The visual style is settled (see section 10): a dark instrument panel with hairline frames, a cyan accent and live particle visuals, defined in `panel/src/styles/tokens.css`.

Screens:

- **Top bar:** logo, proxy and upstream address, tabs, "Add module" (on every tab but the Rack, which has its own slot), the `⌘K` palette, a large main `ARM` switch (SAFE/ARMED).
- **Monitor:**
  - a hero card with the ARM state, a particle sphere of the live traffic, what is running, % hit by chaos and p95; cards for the modules that are on; req/s, disturbed requests and 5xx answers with trends; an activity list of what Vulna did; endpoint health,
  - a 60 s traffic chart (the "seismograph"): each request is a line, height means time, and broken ones are highlighted,
  - a request log with filters (all, broken only, freeze),
  - a detail drawer: status (original and replaced), a timing bar (upstream and added by chaos), which module fired, a body diff "Upstream sent" vs "App received", "Break this endpoint" and "Replay" buttons.
- **Rack:** disturbance modules laid out like a modular synth (fader, knobs, switches, the endpoint the module is patched into), an "Add module" slot.
- **Scenarios:** a timeline with tracks (network, API, data), draggable blocks, a playhead. Built in phase 4; not in the mockup.
- **Device:** a preview of the app's screen (see section 8).
- **Settings:** upstreams, LAN address and QR code for the phone.

Rules that apply regardless of style:
- the "broken" state must not rely on colour alone: a text tag (`500`, `+1200ms`, `mutated`, `dropped`) plus a graphic highlight,
- full keyboard support, visible focus, a `⌘K` command palette,
- `prefers-reduced-motion` turns off motion effects,
- the panel works from ~400 px width without horizontal scrolling.

## 8. Device preview (Device)

A window in the panel with the screen of the app under test, so you can see with your own eyes how the app reacts to disturbances. Potentially the product's biggest differentiator.

| Target | Approach | Difficulty |
|---|---|---|
| Website | iframe in the panel. Vulna also proxies the frontend and strips `X-Frame-Options` / `frame-ancestors`. Device frames (phone, tablet, desktop) | easy |
| Website, stronger version | Chromium via CDP (`Page.startScreencast`): no iframe issues, easy recording | medium |
| Android (emulator and phone) | the scrcpy protocol: an H.264 stream decoded in the browser via WebCodecs, touch and keyboard go back to the device | medium |
| iOS simulator | `simctl io screenshot` in a loop, about 3 fps, view-only (built). Input and live video need idb with a companion that supports the Xcode in use (#34) | medium/hard |
| Physical iPhone | capture over USB (CoreMediaIO) | hard, last |

The most important value is **synchronization with traffic**:
- clicking a broken request in the log seeks the recording to that moment,
- every time a module fires, Vulna takes a screenshot, so after a session there is a gallery of "what the user saw on a 500, a timeout, a null",
- later, recording the whole session (video + traffic) to replay or send to someone.

Layout in Device mode: the app screen in a frame on the left, the chart and log on the right, the detail drawer as an overlay.

Risk: scope can easily balloon, especially on iOS. That is why it is a separate phase after the core.

## 9. Roadmap

| Phase | Scope |
|---|---|
| **1. Core** | Rust workspace, HTTP proxy with WS/SSE, Latency and Error, per-endpoint rules, terminal log, config file |
| **2. Panel** | control API, Monitor (readouts, chart, log, drawer), Rack with rule editing, saving to config |
| **3. Data and network** | opt-in body capture for the drawer's before/after diff, bodies that break off reported as such, Mutate with a before/after preview, Drop, Timeout, Bandwidth, Offline, HAR export |
| **4. Scenarios** | `[[scenario]]` in vulna.toml (blocks on network, API and data tracks, inline or referencing Rack rules), a player with pause, seek and loop that arms Vulna and goes ahead of the Rack, read-only presets, the Scenarios screen with a timeline editor, the running scenario and its block changes on the Monitor, ⌘K, import and export with the rules a scenario uses |
| **5. Device** | iframe for web, Android via scrcpy, sync with the log, auto-screenshots; then the iOS simulator |
| **6. CI** | `vulna run --scenario preset:subway-tunnel -- <tests>`: a scenario played around a test command, a ready line and file, Ctrl-C and SIGTERM passed to the command's process group, documented exit codes and `--expect` checks; the session report (totals, endpoints, rules, the scenario timeline, the slowest and failed requests) as JSON, Markdown and JUnit, also at `/api/report`; a TypeScript client with Playwright and Detox helpers in `packages/`, private and used from source; an example GitHub Actions workflow. The Detox helper is tested against Vulna, not yet with a React Native app |
| **7. Launch** | Done: `vulna --demo`, a demo app built into the binary, with a first-run tour in the panel; a test shop to break, Halftone in `examples/shop` (a shop with its own API, loading, error and retry states, five bugs to find, a `vulna.toml` of its own, and the Playwright suite running against it, Device view included); documentation as Markdown guides in `docs/` (getting started, web, mobile, rules and modules, scenarios, Device view, CI, test helpers, the panel, configuration, the control API, troubleshooting), with a README that shows every feature with a recording of it on the demo shop, recorded by the scripts in `scripts/demos`. A landing page in `site/`, built with Bun and hosted on Vercel at https://vulna.vercel.app, in the panel's style (it imports the panel's tokens) and showing the README's recordings, opening on a drawn illustration of requests going from a phone through Vulna to an API, each module breaking them its own way, and with a traffic chart in the CI section that replays a real `vulna run` of the demo shop through `preset:subway-tunnel`. Launch readiness: third-party notices (`THIRD_PARTY_NOTICES.md`, generated by `scripts/notices/`), a release workflow for `v*` tags, `CHANGELOG.md`, and a launch checklist in `docs/LAUNCH.md`. Publication (the repo going public, the first tag, npm and crates.io, the domain, the posts) is done by hand from that checklist |
| Later | WASM plugins, session recording, physical iPhone, possibly a paid team version |

## 10. Open decisions

To settle before creating the repo:
- [x] **Name:** Vulna (npm and crates.io free; vulna.io and vulna.sh free as of 2026-12-08; the GitHub login `vulna` is taken but not needed).
- [x] **License:** MIT OR Apache-2.0 (dual, the Rust standard). Files `LICENSE-MIT` and `LICENSE-APACHE`.
- [x] **Repo:** `MF-DEEV/vulna` (user account, no organization), private until launch.
- [x] **Language:** everything in English (UI, documentation, code, commits).
- [x] **Config format:** TOML (`vulna.toml`).
- [x] **Platforms in v1:** macOS + Linux. Windows later (do not block it in code, e.g. paths and signals go through abstractions).
- [x] **Panel package manager:** bun.

To decide along the way:
- [x] **Panel's visual style:** a near-black charcoal instrument panel with hairline frames and corner nodes, one cyan accent with a soft glow, lime for what is picked, red-orange for failures, thin Geist Sans numerals with Geist Mono labels, and live particle spheres driven by the traffic (decided 2026-12-09; tokens in `panel/src/styles/tokens.css`).
- [ ] business model (pure open source or open core).

## 11. Working agreement

- **Repo:** `MF-DEEV/vulna`, private, locally in `~/Desktop/Projekty/vulna`.
- **Language:** everything in English. The original plan (in Polish) stays local, outside git; the repo holds this English version, `docs/PLAN.md`.
- **Mockup:** the mockup is kept in the repo as `docs/mockup/index.html` (a layout reference, not a style reference).
- **Git flow:** the first commit (README, licenses, .gitignore, docs) goes directly to `main`, because the repo is empty. After that, only `feat/*`, `fix/*`, `ci/*` branches and PRs. The implementer opens a PR and waits; the reviewer reviews it and squash-merges after CI is green (Dawid approved this flow on 2026-12-08, for this repo only).
- **Commits and PRs:** Conventional Commits, author = Dawid (global git config), no tool attribution (no `Co-Authored-By`, no "Generated with" footers).
- **CI (GitHub Actions):** Rust: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`. Panel: install, typecheck, lint, prettier check, build. PRs on Ubuntu; macOS only on `main` (macOS minutes in a private repo count x10).
- **Dawid's Rust level:** professional. Idiomatic code, no simplification and no explaining the basics.
- **Toolchain on the Mac:** rustup from Homebrew, binary proxies in `/opt/homebrew/opt/rustup/bin` (add to PATH), stable 1.99.1; bun 1.3.14; node 24.
