# Vulna

Vulna is a local reverse proxy with a web panel. You put it between your app and its API, then break the traffic on purpose: add latency, return 500s, drop connections, mangle JSON, go offline. The panel shows each request as it passes, so you can see how the app copes.

```
vulna --target https://api.example.com
  proxy: http://localhost:8080
  panel: http://localhost:8090
```

Point your app's API URL at the proxy and open the panel. Rules live in `vulna.toml` next to your app, so the whole team breaks things the same way.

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
