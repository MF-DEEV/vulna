# Launch checklist

Everything for 0.1.0 is in the repository: the binary, the panel with its first-run tour, the built-in demo app, the docs, the test shop, the landing page, the third-party notices and a release workflow. What's left below needs the owner's accounts and decisions, roughly in this order.

## 1. Fix before going public

Open issues worth closing first, most important first:

- [x] [#42](https://github.com/MF-DEEV/vulna/issues/42): `rust-version` now says 1.88, which the code needs.
- [x] [#29](https://github.com/MF-DEEV/vulna/issues/29): a Chromium left running by a killed Vulna is now stopped, and its profile removed, when Vulna next starts.
- [ ] [#40](https://github.com/MF-DEEV/vulna/issues/40): the panel doesn't show the LAN address and QR code for a phone, which the plan promises. The mobile guide works around it for now.
- [x] [#41](https://github.com/MF-DEEV/vulna/issues/41): Chromium now records a phone at twice its CSS size.
- [ ] [#8](https://github.com/MF-DEEV/vulna/issues/8) and [#7](https://github.com/MF-DEEV/vulna/issues/7): log rows under 44 px, and reduced motion that needs a reload. Both are small.
- [ ] [#6](https://github.com/MF-DEEV/vulna/issues/6): the Monitor chart above about 85 requests a second, which a busy app reaches.

Polish for the landing page (`site/`):

- [x] Sections below the hero stay hidden until they scroll into view, so a full-page capture, a print, or a crawler that never scrolls sees blank sections. Only blocks that start below the fold wait now, and printing shows everything.
- [x] At 400 px, the CI totals row and the comparison table are cut off at the right edge of their scroll boxes with nothing to say they scroll. The totals wrap now, and the table fades at the edge while there is more to see.
- [ ] Add Open Graph and Twitter card tags with a preview image (a capture of the hero chart works).
- [ ] Ship the fonts' licence with the site: copy the two OFL texts (Geist Sans and Geist Mono) from `THIRD_PARTY_NOTICES.md` into `dist/` (or link to that file) when deploying.
- [ ] Re-record the CI section's session with the released binary: `cd site && VULNA_BIN=<absolute path to the release binary> bun run record`. It also needs Playwright's Chromium (see `site/README.md`).

## 2. Things that assume the repository is private

- [ ] `docs/ci.md` (GitHub Actions) builds Vulna with `cargo install --git`, which gives a binary without the panel, and says the install needs a token while the repository is private. After the release, download the release archive in that job instead (it has the panel, is faster and pins a version).
- [ ] "Isn't released yet" and "Nothing is released yet" in `README.md` (the quickstart and Status), `docs/getting-started.md`, `docs/ci.md` and `examples/shop/README.md`, and "isn't on a package registry yet" on the landing page: change them once the binaries are out, and put the download (or `npx vulna`, see section 6) first.
- [ ] The landing page's GitHub, docs and `git clone` links, and its "open source" line, only work for visitors once the repository is public.
- [ ] The film at the top of `README.md` was uploaded while the repository was private, so only people with access can play it. Once the repository is public, open the README signed out: if the film doesn't play, attach it to an issue again and swap the link ([where it lives](media/README.md#the-film)).
- [ ] `docs/PLAN.md` becomes public with the repository. Sections 10 and 11 hold internal notes (the working agreement, local paths, notes about the reviewer). Trim them before flipping the visibility.
- [ ] CI runs macOS only on `main`, because macOS minutes cost about ten times as much as Linux ones in a private repository. Standard runners are free for public repositories, so after going public, run macOS on PRs too and update the comment in `ci.yml` and the CI line in `docs/PLAN.md`.

## 3. Make the repository public

- [ ] Check the history once more for secrets. A quick scan found no tokens or keys, and the local-only root `PLAN.md` (in Polish) and `makieta/` were never committed (they're in `.git/info/exclude`).
- [ ] Settings: a description ("Break your app's API traffic on purpose and watch how it copes"), the website once it's deployed, and topics such as `chaos-engineering`, `proxy`, `testing`, `rust`, `react-native`, `playwright`.
- [ ] A social preview image (Settings > General).
- [ ] Protect `main`: require the CI checks and a pull request.
- [ ] Add `CONTRIBUTING.md` (the checks in README's Development section, Conventional Commits) and `SECURITY.md` (how to report, and that the control API has no authentication by design and should stay on `127.0.0.1`).
- [ ] Turn on private vulnerability reporting, and Discussions if you want questions out of issues.
- [ ] Flip the visibility.

## 4. Tag and release 0.1.0

The release workflow (`.github/workflows/release.yml`) builds `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, each as a `.tar.gz` with the binary (panel included), the README, the changelog, both licences and `THIRD_PARTY_NOTICES.md`, plus a SHA-256 file. It first checks that the tag matches the version in `Cargo.toml`, that `CHANGELOG.md` has a section for it, and that the notices are current. A tag creates a draft release with that changelog section as the notes, and nothing is published until you press Publish.

- [ ] Run the workflow by hand once (Actions > Release > Run workflow). That's a dry run: it builds all four archives and keeps them as workflow artifacts, without a release. It works while the repository is private too; the two macOS jobs are the ones that cost minutes there.
- [ ] The archives carry `README.md` without `docs/`, so its recordings (`docs/media`, about 36 MB) and guide links don't resolve there. Decide whether that is fine, or have the Package step point them at the repository (or ship a shorter README).
- [ ] Download the archives and try each binary: `vulna --version`, then `vulna --demo` and its tour. Check that the panel loads (it's embedded at build time).
- [ ] macOS: the binaries aren't signed or notarized, so a downloaded binary gets Gatekeeper's quarantine. Either say so in the release notes (`xattr -d com.apple.quarantine ./vulna`) or sign and notarize with a Developer ID in the workflow.
- [ ] Put the date in `CHANGELOG.md` (`## [0.1.0] - YYYY-MM-DD`) in a PR and merge it. The workflow refuses a tag whose section still says Unreleased.
- [ ] Tag the merge commit: `git tag -a v0.1.0 -m "Vulna 0.1.0"` then `git push origin v0.1.0`.
- [ ] Review the draft release and publish it.
- [ ] Close [#5](https://github.com/MF-DEEV/vulna/issues/5) if merging didn't. The notices ship in every archive. Serving them from the panel, which the issue also suggests, is left for later.
- [ ] Later: a Homebrew tap, and maybe [cargo-dist](https://github.com/axodotdev/cargo-dist), which the plan names, to replace the hand-written workflow with installers.

## 5. crates.io

Every crate has `publish = false` today. Options:

- Don't publish. People use the release binaries. `cargo install --locked --git https://github.com/MF-DEEV/vulna vulna-cli` still works, but builds a binary without the panel (`panel/dist` isn't in git), so it's only good for CI.
- Publish the CLI as `vulna` (the name was free on 2026-12-08), with `vulna-core`, `vulna-proxy`, `vulna-api` and `vulna-device` as libraries. Two things to solve first. The binary embeds `panel/dist`, which lives outside the crate, so a crates.io build would have no panel: the published crate needs the built panel inside its package (for example copied in by a release step before `cargo publish`). And every library becomes a public API with semver obligations.

Recommendation: binaries and the npm wrapper first, crates.io once the library boundaries settle.

## 6. npm: `npx vulna` (design note, nothing published)

The plan promises `npx vulna --target https://api.example.com`. The way Biome and Turborepo ship native binaries on npm fits:

- A main package `vulna` (free on 2026-12-08) with a small Node launcher, `bin/vulna.js`, and `optionalDependencies` on one package per platform: `@vulna/cli-darwin-arm64`, `@vulna/cli-darwin-x64`, `@vulna/cli-linux-x64-gnu` and `@vulna/cli-linux-arm64-gnu`.
- Each platform package holds the binary from the matching release archive, with `os` and `cpu` set, so npm installs only the one that fits.
- The launcher resolves that package, spawns the binary with the same arguments and stdio, passes SIGINT, SIGTERM and SIGHUP on (`vulna run` relies on them), and exits with its code. With no matching package, it says which platforms exist and how to build from source.
- No postinstall download, not even as a fallback: it breaks with `--ignore-scripts`, corporate proxies and offline caches.
- Versions move together. A job in the release workflow, run after you publish the GitHub release, would publish the platform packages, then `vulna`, through npm's trusted publishing from GitHub Actions (the job needs `id-token: write`, and no npm token is stored). Provenance needs the repository to be public.
- Before that: create the `@vulna` organisation on npm, and decide whether the TypeScript helpers go out at the same time. `@vulna/client`, `@vulna/playwright` and `@vulna/detox` are TypeScript sources today, and the client imports its types from `panel/src/bindings` outside its package. Publishing them needs a build step that compiles to JavaScript with type declarations and copies the bindings in.

## 7. Deploy the landing page

- [x] Host it: Vercel, the `vulna` project on the mf-deev account, at https://vulna.vercel.app (since 2026-12-10). How to deploy a new build is in `site/README.md`.
- [ ] Register the domain. vulna.io and vulna.sh were free on 2026-12-08. Add it to the Vercel project and build with `SITE_URL` set to it, so the link previews point there.
- [ ] Work through the polish in section 1.
- [x] Link it from the repository's About box and the README.

## 8. Posts

- [ ] A short screen recording: the Halftone shop in the Device view while `preset:subway-tunnel` plays, with a broken request picked.
- [ ] Show HN, with a plain title ("Show HN: Vulna, a local proxy that breaks your app's API traffic on purpose") and a first comment on why it exists and what it doesn't do yet (no HTTPS interception, no Windows).
- [ ] r/rust (how the proxy is built: hyper, tower layers, byte-level throttling), r/reactnative and r/webdev (the Device view and the test shop's five bugs), Lobsters, Bluesky, X and Mastodon.
- [ ] A dev.to or blog post walking through the test shop's bugs.
- [ ] Keep the first days free to answer questions and triage issues.
