# The README's recordings

Every GIF in the [README](../../README.md) is a take of the real panel or the real terminal, recorded by a scene in [`scripts/demos`](../../scripts/demos). Each scene writes three files here: `<scene>.gif` for the README, `<scene>.mp4` (H.264) for the landing page, and `<scene>.jpg`, a poster frame.

When a feature changes, update its README section and record its scene again.

## Recording

You need:

- a release build of Vulna with the panel in it: `cd panel && bun run build && cd .. && cargo build --release` (or point `VULNA_BIN` at one),
- Playwright's Chromium (`bunx playwright-core install chromium` in `scripts/demos`, or `PLAYWRIGHT_CHROMIUM_PATH`),
- ffmpeg and [gifski](https://gif.ski) (`brew install ffmpeg gifski`),
- [VHS](https://github.com/charmbracelet/vhs) for the terminal scenes (`brew install vhs`),
- the GitHub CLI, signed in, for `ci-report`, which renders Markdown with GitHub's own renderer,
- for `device-android`, the Android SDK with an emulator image and an AVD (`vulna-e2e` by default, `DEMO_AVD` names another), plus scrcpy (`brew install scrcpy`),
- for `device-ios`, Xcode with an iOS runtime.

Then, from `scripts/demos`:

```
bun install
bun run record --list           # every scene, and what it shows
bun run record                  # all of them
bun run record rack-add         # one scene
bun run record device           # every scene whose name starts with device-
bun run record --reencode hero  # make the files again from the last take's frames
```

Each scene starts the demo shop and a fresh Vulna on ports 19400 to 19411 (`ci-playwright` uses 19420 to 19422 and 19430 to 19431), so a Vulna on the default ports keeps running. A scene stops when something already answers on its ports, instead of driving it. A scene that needs the shop's traffic sends real requests through the proxy while it records. The Android scene boots the emulator headless on ports 19454 and 19455 with a private adb server on 19437 and shuts both down afterwards, also after Ctrl-C. The iOS scene creates an iPhone simulator and deletes it afterwards, or uses the one `DEMO_IOS_UDID` names, and shuts it down again only if it booted it. Takes and frames go to `scripts/demos/out`, which git ignores.

`ci-report` renders the report the `ci-run` take wrote, so record `ci-run` first.

## Scenes

| README section | Scene | Files | What it shows | Code | Re-record |
|---|---|---|---|---|---|
| Intro, [The Monitor](../../README.md#the-monitor) | `hero` | `hero.gif`, `.mp4`, `.jpg` | the live sphere: drag it, hover a request | `panel/src/components/MonitorHero.tsx`, `panel/src/components/HeroSphere.tsx`, `panel/src/gl/hero.ts` | `bun run record hero` |
| [The proxy and the terminal](../../README.md#the-proxy-and-the-terminal) | `cli` | `cli.*` | `vulna.toml` with two upstreams, the banner, the request log | `crates/vulna-cli/src/log.rs`, `crates/vulna-proxy/src/upstream.rs`, `tapes/cli.tape` | `bun run record cli` |
| [Latency](../../README.md#latency) | `module-latency` | `module-latency.*` | the catalogue held for 1.5 s | `crates/vulna-core/src/layer/latency.rs` | `bun run record module-latency` |
| [Bandwidth](../../README.md#bandwidth) | `module-bandwidth` | `module-bandwidth.*` | images over EDGE | `crates/vulna-core/src/bandwidth.rs`, `crates/vulna-core/src/layer/bandwidth.rs` | `bun run record module-bandwidth` |
| [Error](../../README.md#error) | `module-error` | `module-error.*` | a 500 and the shop's Try again | `crates/vulna-core/src/layer/error.rs` | `bun run record module-error` |
| [Timeout](../../README.md#timeout) | `module-timeout` | `module-timeout.*` | a 504 after 2 s | `crates/vulna-core/src/layer/timeout.rs` | `bun run record module-timeout` |
| [Drop](../../README.md#drop) | `module-drop` | `module-drop.*` | a request that hangs | `crates/vulna-core/src/layer/drop.rs` | `bun run record module-drop` |
| [Offline](../../README.md#offline) | `module-offline` | `module-offline.*` | the API gone | `crates/vulna-core/src/layer/offline.rs`, `crates/vulna-core/src/connection.rs` | `bun run record module-offline` |
| [Mutate](../../README.md#mutate) | `module-mutate` | `module-mutate.*` | mutation switches and the preview | `crates/vulna-core/src/mutate.rs`, `panel/src/components/MutatePreview.tsx` | `bun run record module-mutate` |
| [The Rack](../../README.md#the-rack) | `rack-add` | `rack-add.*` | adding a module, its fader and knobs, the switch | `panel/src/components/RackView.tsx`, `panel/src/components/ModuleCard.tsx`, `panel/src/components/ModuleControls.tsx`, `panel/src/components/Knob.tsx`, `panel/src/components/Fader.tsx` | `bun run record rack-add` |
| [The Rack](../../README.md#the-rack) | `rack-edit` | `rack-edit.*` | the filter, a status, a path glob, the switch | `panel/src/components/RackView.tsx`, `panel/src/lib/rackFilter.ts`, `panel/src/lib/rack.ts` | `bun run record rack-edit` |
| [The Rack](../../README.md#the-rack) | `rack-save` | `rack-save.*` | the panel and `vulna.toml` on disk side by side | `crates/vulna-api/src/store.rs`, `crates/vulna-core/src/config.rs` | `bun run record rack-save` |
| [The Rack](../../README.md#the-rack) | `rack-conflict` | `rack-conflict.*` | a hand edit, then a refused panel edit | `crates/vulna-api/src/store.rs`, `panel/src/lib/rack.ts` | `bun run record rack-conflict` |
| [The Monitor](../../README.md#the-monitor) | `monitor-dashboard` | `monitor-dashboard.*` | the whole Monitor, scrolled | `panel/src/App.tsx`, `panel/src/components/MonitorSide.tsx`, `panel/src/components/ModuleCards.tsx`, `panel/src/components/Scope.tsx`, `panel/src/components/Endpoints.tsx` | `bun run record monitor-dashboard` |
| [The Monitor](../../README.md#the-monitor) | `monitor-log` | `monitor-log.*` | Broken only, Freeze, the arrow keys | `panel/src/components/Log.tsx` | `bun run record monitor-log` |
| [The Monitor](../../README.md#the-monitor) | `export` | `export.*` | HAR and the report from the control API | `crates/vulna-api/src/har.rs`, `crates/vulna-api/src/report/markdown.rs`, `tapes/export.tape` | `bun run record export` |
| [Request details](../../README.md#request-details) | `drawer` | `drawer.*` | a mutated request's details and body diff | `panel/src/components/Drawer.tsx`, `panel/src/components/BodyDiff.tsx`, `crates/vulna-core/src/capture.rs` | `bun run record drawer` |
| [Scenarios](../../README.md#scenarios) | `scenarios-player` | `scenarios-player.*` | play, seek, pause, loop | `panel/src/components/ScenarioPlayer.tsx`, `panel/src/components/CueList.tsx`, `crates/vulna-core/src/scenario/player.rs` | `bun run record scenarios-player` |
| [Scenarios](../../README.md#scenarios) | `scenarios-editor` | `scenarios-editor.*` | dragging, stretching and editing blocks | `panel/src/components/Timeline.tsx`, `panel/src/components/BlockInspector.tsx`, `panel/src/lib/timeline.ts` | `bun run record scenarios-editor` |
| [Scenarios](../../README.md#scenarios) | `scenarios-share` | `scenarios-share.*` | export, import, new ids | `panel/src/components/ImportScenario.tsx`, `crates/vulna-api/src/transfer.rs` | `bun run record scenarios-share` |
| [The command palette](../../README.md#the-command-palette) | `palette` | `palette.*` | ⌘K: arm, play a preset, turn a rule on | `panel/src/components/CommandPalette.tsx`, `panel/src/App.tsx` | `bun run record palette` |
| [Device view](../../README.md#device-view) | `device-frame` | `device-frame.*` | the frame's sizes, rotation, the address bar | `panel/src/components/DeviceStage.tsx`, `crates/vulna-proxy/src/frontend.rs` | `bun run record device-frame` |
| [Device view](../../README.md#device-view) | `device-chromium` | `device-chromium.*` | Vulna's Chromium and seeking from the log | `panel/src/components/DeviceScreen.tsx`, `crates/vulna-device/src/chromium.rs`, `crates/vulna-device/src/recording.rs` | `bun run record device-chromium` |
| [Device view](../../README.md#device-view) | `device-screenshots` | `device-screenshots.*` | screenshots when a module fires | `panel/src/components/DeviceScreen.tsx`, `crates/vulna-device/src/recording.rs` | `bun run record device-screenshots` |
| [Device view](../../README.md#device-view) | `device-android` | `device-android.*` | an emulator mirrored, with touch | `crates/vulna-device/src/android.rs`, `crates/vulna-device/src/video.rs`, `panel/src/lib/video.ts` | `bun run record device-android` |
| [Device view](../../README.md#device-view) | `device-ios` | `device-ios.*` | an iOS Simulator, view-only | `crates/vulna-device/src/ios.rs` | `bun run record device-ios` |
| [CI](../../README.md#ci) | `ci-run` | `ci-run.*` | `vulna run`, exit codes, `--expect` | `crates/vulna-cli/src/run/`, `tapes/run.tape`, `tapes/checkout-check.ts` | `bun run record ci-run` |
| [CI](../../README.md#ci) | `ci-report` | `ci-report.*` | that run's Markdown report, rendered | `crates/vulna-api/src/report/markdown.rs` | `bun run record ci-report` |
| [CI](../../README.md#ci) | `ci-playwright` | `ci-playwright.*` | the shop's Playwright tests under `vulna run` | `packages/playwright/src/`, `packages/playwright/e2e/shop.e2e.ts`, `tapes/playwright.tape` | `bun run record ci-playwright` |
| [The control API](../../README.md#the-control-api) | `control-api` | `control-api.*` | curl, a seeded Mutate rule, the same answer twice | `crates/vulna-api/src/routes.rs`, `crates/vulna-core/src/mutate.rs`, `tapes/api.tape` | `bun run record control-api` |
| [Halftone, the demo shop](../../README.md#halftone-the-demo-shop) | `shop-bug` | `shop-bug.*` | bug 2: a null price and a page stuck loading | `examples/shop/web/views/product.ts` | `bun run record shop-bug` |

Scenes live in `scripts/demos/scenes/`, one file per part of the panel, and the tapes in `scripts/demos/tapes/`. A scene is a Playwright script that clicks, drags and types like a person, with a pointer drawn into the page, while the DevTools screencast records every frame Chromium paints. `lib/record.ts` turns the frames into the three files: the GIF at 7 to 12 frames a second through gifski, the MP4 at twice that. A scene's `speed` plays a long take faster, so every loop stays around 12 seconds; the files land in `docs/media` only once all three are encoded.

The Detox helper has no scene: it needs a React Native app, which this repo doesn't have yet.
