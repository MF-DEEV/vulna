# Vulna

Vulna breaks your app's API traffic on purpose, so you can watch what the app does with slow, failing and garbled responses.

It's a local reverse proxy with a web panel. Put it between your app and its API, and from the panel you can add latency, answer with 500s, drop connections halfway, time requests out, slow the network down to EDGE, cut it off entirely, or corrupt the JSON that comes back. Scenarios play all of that on a timeline (a subway tunnel or a bad deploy, say), and the Device view puts your app's screen next to the request log, so you can click a broken request and see what the user saw. The same rules and scenarios run in CI with `vulna run`, which wraps your test command and writes a report.

It works with any app that talks HTTP to an API, web apps and React Native or Expo apps on an emulator, a simulator or a phone alike, as long as you can change the app's API URL.

## Quickstart

Vulna runs on macOS and Linux and isn't released yet, so build it from source with [Rust](https://rustup.rs) and [Bun](https://bun.sh):

```
git clone https://github.com/MF-DEEV/vulna
cd vulna
cd panel && bun install && bun run build && cd ..
cargo install --locked --path crates/vulna-cli
```

Start it in front of your API:

```
vulna --target http://localhost:3000
```

Point your app's API URL at `http://localhost:8080` and open the panel at `http://localhost:8090`. In the Rack, add a Latency module and switch it on, flip ARM, and use your app.

To try it on an app made for breaking, run [Halftone](examples/shop/README.md), the demo shop, and look for its five hidden bugs.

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

Early development. Nothing is released yet, and the CLI, the config format and the API can still change. The [plan](docs/PLAN.md) has the roadmap.

## Development

The Rust workspace lives in `crates/`, the panel (SolidJS, managed with bun) in `panel/`, the test helpers (a bun workspace) in `packages/`, the demo shop in `examples/shop`, and a landing page proposal in `site/`.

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
```

After changing a Rust or panel dependency, run `scripts/notices/generate.sh` (it needs [cargo-about](https://github.com/EmbarkStudios/cargo-about)) to update `THIRD_PARTY_NOTICES.md`; CI checks that it's current.

The TypeScript types for the control API are generated from the Rust types into `panel/src/bindings` whenever `cargo test` runs. Commit them with the Rust change; CI fails when they are out of date.

The packages' tests run the debug binary (`cargo build` first), or the one `VULNA_BIN` names. The end-to-end tests use Playwright's Chromium (`bunx playwright install chromium`), or the browser `PLAYWRIGHT_CHROMIUM_PATH` names.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The binary also contains third-party software, listed with its licences in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
