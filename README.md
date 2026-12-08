# Vulna

Vulna is a local reverse proxy with a web panel. You put it between your app and its API, then break the traffic on purpose: add latency, return 500s, drop connections, mangle JSON, go offline. The panel shows each request as it passes, so you can see how the app copes.

```
vulna --target https://api.example.com
```

Point your app's API URL at the proxy (`http://localhost:8080` by default) and every request shows up in the terminal. Rules live in `vulna.toml` next to your app, so the whole team breaks things the same way:

```toml
seed = 42  # optional, makes probabilities reproducible

[[upstream]]
name = "api"
url = "http://localhost:3000"

[[upstream]]
name = "auth"
url = "https://auth.example.com"
prefix = "/auth"          # longest matching prefix wins
strip_prefix = true

[[rule]]
id = "slow-feed"
module = "latency"
method = "GET"
path = "/api/feed"        # glob: * stays in one segment, ** crosses segments
delay_ms = 1200
jitter_ms = 300

[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
probability = 30          # percent, default 100
status = 500              # any 4xx or 5xx
header = { name = "x-beta", value = "1" }  # optional
```

Vulna starts in SAFE mode and passes traffic through untouched. Start it with `--arm` to apply the rules. Each rule rolls its own probability, and at most one rule per module fires on a request, so a request can be both slow and failing. The injected error still goes to the upstream first, so the log shows what the upstream answered next to what your app got.

WebSockets and server-sent events are passed through. Run `vulna --help` for the rest of the flags.

The web panel is not there yet; it is the next milestone.

## Status

Early development. Nothing is released yet, and the CLI, config format and API will change without notice. See [docs/PLAN.md](docs/PLAN.md) for the plan and roadmap, and [docs/mockup/index.html](docs/mockup/index.html) for a static mockup of the panel layout.

## Development

The Rust workspace lives in `crates/` and the panel (SolidJS, managed with bun) in `panel/`.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

cd panel
bun install
bun run typecheck && bun run lint && bun run format:check && bun run build
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
