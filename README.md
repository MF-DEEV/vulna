<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/vulna-logo-readme.svg" />
    <img alt="Vulna" src="docs/brand/vulna-logo-readme-light.svg" width="380" />
  </picture>
</h1>

https://github.com/user-attachments/assets/a1ef627c-e164-415f-b1c9-12bb692d78d0

<p align="center"><sub>The app in the film is <a href="https://jellyfin.org">Jellyfin</a>, which isn't affiliated with Vulna. The movies in it are by the <a href="https://studio.blender.org">Blender Foundation</a>, <a href="docs/media/README.md#the-film">CC BY</a>.</sub></p>

<p align="center">
  <a href="https://github.com/MF-DEEV/vulna/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/MF-DEEV/vulna?style=flat-square&labelColor=0b0f14&color=2b7f94"></a>
  <a href="https://github.com/MF-DEEV/vulna/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/MF-DEEV/vulna/ci.yml?branch=main&style=flat-square&labelColor=0b0f14&label=CI"></a>
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-2b7f94?style=flat-square&labelColor=0b0f14"></a>
</p>

<p align="center"><a href="https://vulna.vercel.app">vulna.vercel.app</a></p>

Vulna breaks your app's API traffic on purpose, so you can watch what the app does with slow, failing and garbled responses.

It's a local reverse proxy with a web panel. Put it between your app and its API, and from the panel you can add latency, answer with 500s, drop connections halfway, time requests out, slow the network down to EDGE, cut it off entirely, or corrupt the JSON that comes back. Scenarios play all of that on a timeline (a subway tunnel or a bad deploy, say), and the Device view puts your app's screen next to the request log, so you can click a broken request and see what the user saw. The same rules and scenarios run in CI with `vulna run`, which wraps your test command and writes a report.

It works with any app that talks HTTP to an API, web apps and React Native or Expo apps on an emulator, a simulator or a phone alike, as long as you can change the app's API URL.

![The Monitor: a sphere of particles where every request of a test shop flows into the core, broken ones in red-orange, next to the share of requests a module hit and the p95. The pointer turns the sphere and rests on a request to show its method, path and status.](docs/media/hero.gif)

Every GIF in this README is the real panel and the real binary. The tour's runs on the demo app built into Vulna; the others break a small test shop. Scripts in [`scripts/demos`](scripts/demos) record them, so any of them can be recorded again when its feature changes. The longer ones play back a little faster than they happened.

## Contents

- [Quickstart](#quickstart)
- [Features](#features)
  - [Onboarding tour](#onboarding-tour)
  - [The proxy and the terminal](#the-proxy-and-the-terminal)
  - [Seven modules](#seven-modules): [Latency](#latency), [Bandwidth](#bandwidth), [Error](#error), [Timeout](#timeout), [Drop](#drop), [Offline](#offline), [Mutate](#mutate)
  - [The Rack](#the-rack)
  - [The Monitor](#the-monitor)
  - [Request details](#request-details)
  - [Scenarios](#scenarios)
  - [The command palette](#the-command-palette)
  - [Device view](#device-view)
  - [CI](#ci)
  - [The control API](#the-control-api)
- [Documentation](#documentation)
- [Status](#status)
- [Development](#development)
- [License](#license)

## Quickstart

Download the archive for your Mac or Linux machine from the [latest release](https://github.com/MF-DEEV/vulna/releases/latest), unpack it and put `vulna` on your `PATH`. The macOS binary isn't notarized, so if a browser downloaded it, run `xattr -d com.apple.quarantine vulna` once.

Or build it from source with [Rust](https://rustup.rs) and [Bun](https://bun.sh):

```
git clone https://github.com/MF-DEEV/vulna
cd vulna
cd panel && bun install && bun run build && cd ..
cargo install --locked --path crates/vulna-cli
```

Try it first on the demo app built into Vulna:

```
vulna --demo
```

Open the panel at `http://localhost:8090`. A tour starts and walks you through it, and the demo app already sends its calls through the proxy, so there is something to break right away. Nothing is saved.

Then start it in front of your own API:

```
vulna --target http://localhost:3000
```

Point your app's API URL at `http://localhost:8080` and open the panel. In the Rack, add a Latency module and switch it on, flip ARM, and use your app.

## Features

### Onboarding tour

The first time you open the panel, a tour walks you through Vulna in eleven short steps: pointing an app at the proxy, arming Vulna and switching a rule on, watching requests break and opening one, the Device view, a scenario, and the same run in CI. A spotlight sits on the real control and a card says what it does. Press "Show me" and a cursor does the step on the live panel, or press "I'll do it" and the tour waits for you. The last card offers to undo what the tour changed.

It runs best on `vulna --demo`, which brings an app to break, and it remembers where you left off. ⌘K "Start the tour" brings it back. See [the tour](docs/panel.md#the-tour).

![The tour on vulna --demo: a card next to each control, and Show me sending a cursor that arms Vulna, switches on the items-500 rule, opens a broken request in the drawer, starts the demo app as a phone, plays the subway tunnel, and undoes it all at the end.](docs/media/tour.gif)

### The proxy and the terminal

Vulna sits between your app and its API. Your app sends its calls to the proxy (`http://localhost:8080`), and Vulna forwards them to one or more upstreams, picked by path prefix, so an API and an auth server can share one proxy. HTTP/1.1 and HTTP/2 (h2c) work, and WebSockets and server-sent events pass through. Vulna starts SAFE and passes traffic untouched until you arm it, with the ARM switch in the panel, `--arm`, or `armed = true`.

The terminal prints where everything listens, then one line per request, tagged with what a module did to it. Rules, scenarios and upstreams live in `vulna.toml` in your app's repo, so the whole team breaks things the same way.

![A terminal: cat vulna.toml shows two upstreams and two rules, then vulna --arm prints its banner with the proxy, the panel and both upstreams, and request lines scroll by, some tagged with the delay latency:slow-catalog added and 404 error:images-404.](docs/media/cli.gif)

Guides: [Getting started](docs/getting-started.md), [web apps](docs/web.md), [mobile apps](docs/mobile.md), [configuration](docs/configuration.md).

### Seven modules

A rule matches requests by method, path glob and header, fires on a share of them, and applies one module. At most one rule of each module fires on a request, and different modules combine, so a request can be slow and failing at once. The takes below show each one on a test shop, in the Device view's frame on the left with the request log on the right. Every setting is in [Rules and modules](docs/rules.md).

#### Latency

Holds the response for a delay, plus or minus some jitter. The log tags the request with the delay it added. See [Latency](docs/rules.md#latency).

![The shop's catalogue in a phone frame: picking a category shows "Loading prints…" for a second and a half, while the log tags each catalogue request +1300ms and so on.](docs/media/module-latency.gif)

#### Bandwidth

Slows matching requests down to a network: EDGE, 3G, 4G and Wi-Fi from Apple's Network Link Conditioner, or your own rates and round trip. Requests one rule slows share its rate, the way parallel downloads share a phone's connection. See [Bandwidth](docs/rules.md#bandwidth).

![A print's page over EDGE: its large image paints slowly from the top while the log tags the image requests throttled EDGE.](docs/media/module-bandwidth.gif)

#### Error

Replaces the response with any 4xx or 5xx, optionally with a body of your own. The request still reaches your API first, so the log shows what the API said next to what the app got, and the upstream's CORS headers stay on the answer. See [Error](docs/rules.md#error).

![With catalog-500 on, the shop's catalogue shows "Something went wrong on our side, the server answered 500" with a Try again button. Picking a category and pressing Try again get the same answer, and the log shows the upstream's 200 struck through next to 500 injected.](docs/media/module-error.gif)

#### Timeout

Gives up after a limit and answers 504 (or another status), the way a gateway in front of a slow backend does. See [Timeout](docs/rules.md#timeout).

![Opening a print: every try waits two seconds and gets a 504, the shop says Still trying, attempt 3 of 3, and the log tags each request 504.](docs/media/module-timeout.gif)

#### Drop

Breaks the connection instead of the response: before the headers, partway through the body, or by holding it open and never answering. See [Drop](docs/rules.md#drop).

![Opening a print with the hang mode on: the page shows "Loading print…" and, after five seconds, "The shop is taking too long to answer" with Try again, while the log marks the request hung.](docs/media/module-drop.gif)

#### Offline

Acts as if the network went away: matching requests never reach the API, and Vulna resets their connections. An Offline rule on every request takes the network down, open connections included. See [Offline](docs/rules.md#offline).

![With the whole API offline, the shop shows "Can't reach the shop". Picking a category ends the same way after the shop's retries, and the log lists the reset connections.](docs/media/module-offline.gif)

#### Mutate

Corrupts JSON responses: nulls, wrong types, missing keys, empty arrays, very long strings and odd characters, in a share of the values. "Preview on a sample" runs the module's settings on a document you can edit and shows it before and after, so you can find a seed you like and keep it. See [Mutate](docs/rules.md#mutate).

![The catalog-junk module in the Rack: two more mutations are switched on, the preview opens with the sample before and after, Mutate again changes other values, and Keep seed pins the seed on the module.](docs/media/module-mutate.gif)

### The Rack

The Rack edits the rules live, laid out like a modular synth. "Add module" adds any of the seven, and each module has a fader and knobs (drag them, scroll them, or use the arrow keys), a method, a path glob, how often it fires, and an on/off switch. A chip says whether it is firing, idle or off, and All, On and Off filter the list. See [Rules and modules](docs/rules.md) and [the panel](docs/panel.md#rack).

![An empty Rack: Add module, Latency, the path set to /api/products/*, the delay fader and the jitter and fires knobs turned, and the switch flipped on, after which the module starts firing.](docs/media/rack-add.gif)

![The Rack with the shop's rules: the On and Off filters, then catalog-500 changed to answer 503 on every path under /api/products and switched on, and back to All.](docs/media/rack-edit.gif)

Every change applies to the running proxy right away and is saved to `vulna.toml`, touching only the rules and scenarios and keeping your comments. `--no-save` keeps edits in memory while you're only trying things.

![The Rack on the left and vulna.toml on disk on the right: adding an Error module writes a new rule table, and each change in the panel (the status, the path, how often it fires, the switch) shows up as a changed line in the file.](docs/media/rack-save.gif)

If someone edits the rules in `vulna.toml` by hand while Vulna runs, the next edit from the panel is refused instead of overwriting theirs, and the panel says why.

![The file's delay is changed by hand from 800 to 2000 while Vulna runs. Turning a knob in the panel then shows an error next to the module saying the file changed outside Vulna, and the module goes back to what Vulna runs.](docs/media/rack-conflict.gif)

### The Monitor

The Monitor's sphere (the first GIF in this README) draws every request as a particle flowing into its core: slow ones drift, broken ones flare red-orange, mutated ones glitch. Drag it to turn it, hover a particle to read its request, and click one to open it. Around it are the share of requests a module hit and the p95, throughput, an Activity list of what Vulna did, a card for each module that is on, a 60-second chart where every request is a line, and an endpoint table with how many requests reached the app whole. See [the panel](docs/panel.md#monitor).

![The whole Monitor with traffic flowing: the hero card, throughput and Activity, module cards with their small spheres, the 60-second chart, and the endpoint table, where Inspect opens an endpoint's newest broken request.](docs/media/monitor-dashboard.gif)

The request log below it filters to broken requests only and freezes, and the arrow keys move through it. Broken requests always carry a text tag (`500 injected`, `+1200ms`, `mutated 3`, `cut after 512 B`), so nothing depends on colour.

![The request log: Broken only hides the requests that passed, Freeze holds the list still, picking a request opens its details, and the arrow keys step to the next ones.](docs/media/monitor-log.gif)

The log exports as a HAR file that browser dev tools and HTTP debuggers import, and the session report exports as Markdown, from the panel or the control API. See [HAR export](docs/panel.md#har-export) and [the session report](docs/ci.md#session-report).

![A terminal: curl downloads the request log as HAR from the control API, jq counts its entries and shows what Vulna did to the broken ones, and the session report comes back as Markdown.](docs/media/export.gif)

### Request details

Pick a request and its details open: what happened to it in a word (PASSED, SLOWED, BROKEN, MUTATED, CUT SHORT and so on), the status the API sent next to the one the app got, the delay Vulna added, the rule that fired, the values Mutate changed, and, with body capture on (`--capture`), the body the upstream sent next to the body the app received. With the Device view recording, it also shows what the app looked like right after the response. See [body capture](docs/panel.md#body-capture).

![A mutated catalogue request opened from the log: MUTATED, 200 from the upstream and 200 to the app, the rule catalog-junk with the JSON pointers of the values it changed, a still of the shop from the recording, and the upstream's body next to the app's.](docs/media/drawer.gif)

### Scenarios

A scenario turns disturbances on and off over time, on network, API and data tracks, so you can replay a bad commute or a bad deploy instead of flipping modules by hand. Five presets come with Vulna (subway tunnel, Black Friday, bad deploy, flaky mobile and bad data), and your own scenarios live in `vulna.toml` next to the rules they use. The player plays, pauses, seeks and loops, arms Vulna when it starts, and the cue list shows every block's start and end. See [Scenarios](docs/scenarios.md).

![The subway tunnel preset: Play, a click on the ruler that moves the playhead to just before the tunnel, the tunnel block turning on and the network track firing, Pause, the Loop switch and Resume.](docs/media/scenarios-player.gif)

The timeline is an editor. Drag a block along its track or onto another, drag its edges to change when it starts and ends, and edit it below the timeline: its name, times, track, and the module or Rack rules it turns on. The + next to a track adds a block. It all works from the keyboard too.

![The shop's Flash sale scenario: a block dragged later, stretched by its edge and moved to the data track, its status changed from 429 to 503 in the inspector, and a new block added on the API track.](docs/media/scenarios-editor.gif)

A scenario exports as TOML or JSON together with the Rack rules it uses, and imports back in one step. When its id is taken by something different, "Import under new ids" takes the next free ones.

![Export TOML downloads the Train ride scenario. Importing a changed copy of it is refused because the id is taken, and Import under new ids adds it as train-ride-2.](docs/media/scenarios-share.gif)

### The command palette

⌘K (Ctrl K) opens a palette for the common actions: arm and disarm, start the tour, switch tabs, add modules, turn rules on and off, change a Bandwidth profile, turn body capture on and off, export HAR, play, pause, resume and stop scenarios, import one, and pause the panel's motion. The whole panel works with the keyboard alone and from about 400 px wide. See [the keyboard](docs/panel.md#keyboard).

![⌘K, "arm" and Enter arms Vulna; ⌘K, "subway" and Enter plays the subway tunnel preset; ⌘K and "catalog-500" turns that rule on, and the Monitor's Activity shows each step.](docs/media/palette.gif)

### Device view

The Device tab shows your app next to its traffic: the screen on the left, the chart and the log on the right. Pick a broken request and its details open beside the screen. The screen comes from one of four places, below. See [Device view](docs/device-view.md).

#### Frame

Pass `--frontend` with your dev server, and Vulna serves your web app on a port of its own and frames it in the panel. Pick Phone, Tablet, Laptop or Fill, rotate it, and type a path in the address bar. See [Frame](docs/device-view.md#frame).

![The shop in the frame at phone size, then tablet, laptop and fill, back to phone, rotated and back, and /p/orbit typed into the address bar.](docs/media/device-frame.gif)

#### Chromium

Vulna runs your app in a headless Chromium of its own and streams its screen. Phone and tablet sizes get a mobile user agent and touch input. It records every frame, so picking a request in the log jumps the screen to what the app showed 0.6 s after the response, and Live goes back. See [Chromium](docs/device-view.md#chromium).

![Start Chromium opens the shop. A tap on Landscape loads that category, ⌘K turns catalog-500 on, a tap on Abstract shows the shop's error, and picking the earlier requests in the log replays those moments on the screen.](docs/media/device-chromium.gif)

#### Screenshots

Switch on "Screenshot when a module fires" (or pass `--screenshots`) and Vulna keeps the screen as it stood 0.6 s after every request a module fired on, at most one a second. The gallery shows what the user saw at each one, and picking a screenshot opens its request. See [Screenshots](docs/device-view.md#screenshots).

![With every catalogue request answered 503, two taps on categories leave a row of screenshots of the shop's error. The gallery opens, and picking one shows its request and that moment of the recording.](docs/media/device-screenshots.gif)

#### Android

Vulna mirrors an Android phone or emulator the way scrcpy does, without scrcpy's window: the screen streams into the panel, clicks and drags go back as touches, and the proxy's port becomes the device's own `localhost`. It needs adb and scrcpy 4 or later. See [Android](docs/device-view.md#android).

![An Android emulator mirrored in the panel: Mirror opens the shop in the device's browser, a tap on Landscape shows Loading prints while a Latency rule holds the catalogue, and a drag scrolls the list like a finger.](docs/media/device-android.gif)

#### iOS Simulator

Vulna shows an iOS Simulator, view-only, from `simctl` screenshots about three times a second, and opens your app in the simulator's Safari. It needs a Mac with Xcode. Input and live video are on the roadmap ([#34](https://github.com/MF-DEEV/vulna/issues/34)). See [iOS Simulator](docs/device-view.md#ios-simulator).

![An iOS Simulator in the panel: Mirror shows its screen and opens the shop in its Safari, the catalogue answers 500, and picking that request in the log replays that moment of the simulator's screen next to its details.](docs/media/device-ios.gif)

### CI

`vulna run` plays a scenario around your test command, with nobody at the panel. The command gets `VULNA_PROXY_URL` and `VULNA_PANEL_URL`, Vulna passes Ctrl-C and SIGTERM on to the command's whole process group, and it exits with the command's code. `--expect` checks the session report: `--expect 'scenario_fired>=1'` fails a run in which the scenario never touched a request, which usually means the app wasn't talking to the proxy. A failed check turns a passing command's 0 into 69. See [CI and `vulna run`](docs/ci.md).

![A terminal: vulna run plays a scenario that answers half the orders 503 around a script that retries, the script passes and the run exits 0. The same run with --expect 'failed<=0' exits 69, since the check failed even though the command passed.](docs/media/ci-run.gif)

`--report` writes the session report as JSON, Markdown, JUnit XML or HAR. The Markdown fits a GitHub Actions job summary: totals, the checks, the scenario's timeline and the rules that fired, with the slowest and failed requests folded away.

![The Markdown report of that run as GitHub renders it: a table of totals, the checks, the scenario timeline and the rules that fired, with a folded section opened.](docs/media/ci-report.gif)

The [Playwright helper](docs/test-helpers.md#playwright) gives each test a `vulna` fixture that switches rules on for that test and puts them back afterwards. Under `vulna run` the tests attach to that Vulna, and the report covers all of them. These are the test shop's own tests.

![A terminal: vulna run around the shop's Playwright tests that look for its bugs. The tests pass one by one, and the run exits 0.](docs/media/ci-playwright.gif)

The [Detox helper](docs/test-helpers.md#detox) registers Jest hooks that attach to Vulna (or start one), give an Android device the proxy's port as its own `localhost`, hand the app the proxy's address as a launch argument, and put back what each test changed. Its tests run against a real Vulna with a stand-in for Detox's `device`; it hasn't been tried with Jest, Detox or a React Native app yet, so there is no recording of it.

The [GitHub Actions example](docs/ci.md#github-actions) runs a Playwright suite on a flaky mobile network, writes the report to the job summary, and keeps the report files as an artifact. This repo's own CI runs the same kind of step against the test shop.

### The control API

Everything the panel does goes through a REST and WebSocket API on the panel's port, which the [TypeScript client](docs/test-helpers.md#client) wraps and your scripts can call too. Set `seed` in `vulna.toml` (or pass `--seed`) and probabilities, jitter and mutations come out the same for the same requests in the same order, so a broken run can be replayed. A Mutate rule with a seed of its own changes every response the same way, as below. See [the control API](docs/control-api.md).

![A terminal: curl arms Vulna and adds a Mutate rule with seed 3. The same product comes back from the proxy mangled the same way twice, and whole again once Vulna is disarmed.](docs/media/control-api.gif)

## Documentation

The [docs](docs/README.md) have a guide for each part:

- [Getting started](docs/getting-started.md)
- [Web apps](docs/web.md) and [mobile apps](docs/mobile.md)
- [Rules and modules](docs/rules.md) and [scenarios](docs/scenarios.md)
- [Device view](docs/device-view.md)
- [CI and `vulna run`](docs/ci.md) and [test helpers](docs/test-helpers.md)
- [The panel](docs/panel.md)
- [Configuration](docs/configuration.md) and the [control API](docs/control-api.md)
- [Troubleshooting and FAQ](docs/troubleshooting.md)

## Status

Early development. Until 1.0, a minor version can change the CLI, the config format or the API, and the [changelog](CHANGELOG.md) says what changed. What comes next is in the [milestones](https://github.com/MF-DEEV/vulna/milestones).

## Development

[CONTRIBUTING.md](CONTRIBUTING.md) says how to send a change, and [SECURITY.md](SECURITY.md) how to report a vulnerability.

The Rust workspace lives in `crates/`, the panel (SolidJS, managed with bun) in `panel/`, the test helpers (a bun workspace) in `packages/`, a test shop in `examples/shop` that the end-to-end tests and most recordings break ([Halftone](examples/shop/README.md), with five bugs to find), the landing page in `site/`, the scripts that record this README's demos in `scripts/demos`, and the logo with the script that draws it in `docs/brand` and `scripts/brand`.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

cd panel
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run build

cd ../packages
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run test:e2e

cd ../examples/shop
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test

cd ../../site
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run build

cd ../scripts/demos
bun install
bun run typecheck && bun run lint && bun run format:check
```

After changing a Rust or panel dependency, run `scripts/notices/generate.sh` (it needs [cargo-about](https://github.com/EmbarkStudios/cargo-about)) to update `THIRD_PARTY_NOTICES.md`; CI checks that it's current.

The TypeScript types for the control API are generated from the Rust types into `panel/src/bindings` whenever `cargo test` runs. Commit them with the Rust change; CI fails when they are out of date.

The packages' tests run the debug binary (`cargo build` first), or the one `VULNA_BIN` names. The end-to-end tests use Playwright's Chromium (`bunx playwright install chromium`), or the browser `PLAYWRIGHT_CHROMIUM_PATH` names.

### Keeping the README current

Each GIF above comes from a scene in `scripts/demos`, run against a release build, with the test shop or `vulna --demo`. When you change a feature the README shows, update its section and record its scene again:

```
cd panel && bun run build && cd ..
cargo build --release
cd scripts/demos && bun install
bun run record --list         # the scenes
bun run record rack-add       # one scene, or a prefix such as rack or device
```

[`docs/media/README.md`](docs/media/README.md) maps every section to its scene, its files and the code it shows, and says what each scene needs.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The binary also contains third-party software, listed with its licences in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
