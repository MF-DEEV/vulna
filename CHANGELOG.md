# Changelog

All notable changes to Vulna are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Until 1.0, a minor version can change the CLI, `vulna.toml` or the control API.

## [0.1.1] - 2026-12-27

### Fixed

- In the scenario editor, the message about a time it can't read no longer disappears when the scenario updates.

## [0.1.0] - 2026-12-24

The first release: a local reverse proxy and web panel for breaking an app's API traffic on purpose, for macOS and Linux.

### Proxy

- HTTP/1.1 and HTTP/2 (h2c) reverse proxy in front of one or more upstreams, matched by path prefix, with `http` and `https` upstreams. WebSockets and server-sent events pass through.
- Rules in `vulna.toml`, each matching a method, a path glob and optionally a header, with a probability and an on/off switch. At most one rule of each module fires on a request, and modules combine.
- Seven modules: Latency (with jitter), Error (any 4xx or 5xx, with a body), Timeout, Drop (before the headers, mid-body, or a hung connection), Bandwidth (EDGE, 3G, 4G, Wi-Fi or custom rates, with the round trip), Offline (resets requests, or the whole network), and Mutate (nulls, wrong types, missing keys, empty arrays, long strings and odd characters in JSON).
- SAFE and ARMED modes, a global seed for reproducible runs, and CORS kept intact on injected errors.
- A request log in the terminal that tags what each module did.

### Panel and control API

- A web panel served by the binary: the Monitor with a live particle sphere of the traffic, cards for the modules that are on, a 60-second chart, throughput and activity, a filterable log, a detail drawer that names what happened to a request, and endpoint health; the Rack for editing rules live, with a particle sphere and a state chip per module and an All, On and Off filter; and a ⌘K command palette.
- Optional body capture, with the body the upstream sent next to the body the app got, and a Mutate preview on a sample document.
- The computer's address on the local network, with a QR code, for reaching the proxy or the web app from a phone.
- HAR export of the request log.
- A REST and WebSocket control API, with TypeScript types generated from the Rust types. Edits are saved to `vulna.toml`, keeping comments and refusing to overwrite changes made by hand; `--no-save` keeps them in memory.

### Scenarios

- `[[scenario]]` timelines with blocks on network, API and data tracks, each a disturbance of its own or a set of Rack rules.
- A player with play, pause, seek and loop, and seeded dice per scenario.
- Five read-only presets: subway tunnel, Black Friday, bad deploy, flaky mobile and bad data.
- The Scenarios tab with a timeline editor that works with the keyboard, a player that shows what is on and how often each track fires, a cue list of every block's start and end, and import and export of a scenario with the rules it uses.

### Device view

- Your app's frontend served on a port of Vulna's own and framed in the panel, next to its traffic.
- A headless Chromium that Vulna starts (the one you name, or the one Playwright downloaded), with touch input for phone and tablet sizes, recording every frame.
- Android devices mirrored over scrcpy's protocol (scrcpy 4 or later), with touch and keys, and the proxy's port given to the device as its own `localhost`. Tried so far on an emulator.
- iOS Simulators shown view-only through `simctl`.
- Seeking the recording from any request, and optional screenshots when a module fires.

### CI

- `vulna run`, which plays a scenario around a test command, passes signals to its process group and exits with its code, or runs in the background with a ready line and a ready file.
- `--expect` checks on the session report, which `vulna run` writes as JSON, Markdown or JUnit (and the request log as HAR), and `/api/report` serves at any time.
- A TypeScript client, a Playwright fixture and Detox hooks in `packages/`, used from source. The Detox hooks are tested against Vulna, not yet in a React Native app.

### Known limitations

- No HTTPS interception: the app talks to Vulna over HTTP, and Vulna can forward to HTTPS upstreams.
- macOS and Linux only. The macOS binaries aren't notarized ([how to run them](https://github.com/MF-DEEV/vulna/blob/main/docs/getting-started.md#install)).
- The iOS Simulator is view-only, and a physical iPhone isn't supported.
- The control API has no authentication. Keep it on `127.0.0.1`.

### First run

- `vulna --demo` starts a small demo app inside Vulna: a JSON API and a page that calls it through the proxy, with requests of its own every second or so and six rules to switch on. It needs no config, and nothing is saved.
- A tour in the panel for the first visit: eleven steps from connecting an app to CI, with a spotlight on the real control for each hands-on step. "Show me" lets a cursor do the step on the live panel, "I'll do it" waits for you, and the last card offers to undo what the tour changed. ⌘K "Start the tour" brings it back.

### Elsewhere in the repository

- Halftone, a test shop in `examples/shop` with its own `vulna.toml` and five bugs to find, which the end-to-end tests and most recordings break.
- A README that opens with a one-minute film and shows every feature with a recording of it working, and the scripts in `scripts/demos` that make those recordings again.
- Guides under `docs/`, a landing page in `site/` (live at https://vulna.vercel.app), a logo in `docs/brand/`, third-party notices in `THIRD_PARTY_NOTICES.md`, and a release workflow for `v*` tags.

[0.1.1]: https://github.com/MF-DEEV/vulna/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/MF-DEEV/vulna/releases/tag/v0.1.0
