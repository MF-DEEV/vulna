# Contributing

Found a bug or missing something? Open an issue first, unless the fix is small. For a vulnerability, see [SECURITY.md](SECURITY.md) instead.

## Set up

You need [Rust](https://rustup.rs) 1.88 or later, [Bun](https://bun.sh) 1.3 or later, and Node 24 for the browser tests.

```
cd panel && bun install && bun run build && cd ..
cargo run -p vulna-cli -- --demo
```

The panel opens at `http://localhost:8090`. The README's [Development](README.md#development) section says what lives in which folder and lists every check.

## Send a change

1. Branch from `main`: `feat/...`, `fix/...`, `docs/...` or `ci/...`.
2. Add a test that fails without your change, where a test is possible.
3. Run the checks for the folders you touched. CI runs the same ones.
4. Open a pull request against `main`. It's squash merged, so its title becomes the commit message. Write it as a [Conventional Commit](https://www.conventionalcommits.org), such as `fix(panel): keep the playhead where it was dropped`.

A few files have to change together:

- `cargo test` regenerates the control API's TypeScript types in `panel/src/bindings`. Commit them with the Rust change.
- After adding or updating a dependency of the binary or the panel, run `scripts/notices/generate.sh`.
- When behaviour changes, update its guide in `docs/` and add a line to `CHANGELOG.md`.
- When a feature the README shows changes, record its GIF again ([how](README.md#keeping-the-readme-current)).

## License

Contributions are licensed under MIT and Apache-2.0, like the rest of the project.
