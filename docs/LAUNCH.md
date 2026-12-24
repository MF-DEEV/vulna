# Launch checklist

Everything for 0.1.0 is in the repository: the binary, the panel with its first-run tour, the built-in demo app, the docs, the test shop, the landing page, the third-party notices and a release workflow. What's left below needs the owner's accounts and decisions, roughly in this order.

## 1. Fix before going public

Open issues worth closing first, most important first:

- [x] [#42](https://github.com/MF-DEEV/vulna/issues/42): `rust-version` now says 1.88, which the code needs.
- [x] [#29](https://github.com/MF-DEEV/vulna/issues/29): a Chromium left running by a killed Vulna is now stopped, and its profile removed, when Vulna next starts.
- [x] [#40](https://github.com/MF-DEEV/vulna/issues/40): the panel shows the address for a phone, with a QR code.
- [x] [#41](https://github.com/MF-DEEV/vulna/issues/41): Chromium now records a phone at twice its CSS size.
- [x] [#8](https://github.com/MF-DEEV/vulna/issues/8) and [#7](https://github.com/MF-DEEV/vulna/issues/7): log rows are 44 px on touch screens, and the panel follows a change of the reduced motion setting.
- [x] [#6](https://github.com/MF-DEEV/vulna/issues/6): the Monitor chart groups requests when there are too many to draw one by one.

Polish for the landing page (`site/`):

- [x] Sections below the hero stay hidden until they scroll into view, so a full-page capture, a print, or a crawler that never scrolls sees blank sections. Only blocks that start below the fold wait now, and printing shows everything.
- [x] At 400 px, the CI totals row and the comparison table are cut off at the right edge of their scroll boxes with nothing to say they scroll. The totals wrap now, and the table fades at the edge while there is more to see.
- [ ] Add Open Graph and Twitter card tags with a preview image (a capture of the hero chart works).
- [ ] Ship the fonts' licence with the site: copy the two OFL texts (Geist Sans and Geist Mono) from `THIRD_PARTY_NOTICES.md` into `dist/` (or link to that file) when deploying.
- [ ] Re-record the CI section's session with the released binary: `cd site && VULNA_BIN=<absolute path to the release binary> bun run record`. It also needs Playwright's Chromium (see `site/README.md`).

## 2. Things that assume the repository is private

- [ ] `docs/ci.md` (GitHub Actions) installs Vulna with `cargo install --git --tag`, and says that needs a token while the repository is private. Once it's public, download the release archive in that job instead, which is faster and has the panel.
- [x] The README and the guides put the Linux download first.
- [ ] The landing page only shows how to build from source. Add the download there, and the macOS one to the README and Getting started once it exists.
- [ ] The landing page's GitHub, docs and `git clone` links, and its "open source" line, only work for visitors once the repository is public.
- [ ] The film at the top of `README.md` was uploaded while the repository was private, so only people with access can play it. Once the repository is public, open the README signed out: if the film doesn't play, attach it to an issue again and swap the link ([where it lives](media/README.md#the-film)).
- [x] `docs/PLAN.md` holds no internal notes any more. Older versions of it stay in the git history.
- [x] CI runs macOS once a week or by hand while the repository is private, because a macOS minute costs ten Linux ones. In a public repository, where standard runners are free, `ci.yml` runs macOS every time by itself.

## 3. Make the repository public

- [ ] Check the history once more for secrets. A quick scan found no tokens or keys, and the local-only root `PLAN.md` (in Polish) and `makieta/` were never committed (they're in `.git/info/exclude`).
- [ ] Settings: a description ("Break your app's API traffic on purpose and watch how it copes"), the website once it's deployed, and topics such as `chaos-engineering`, `proxy`, `testing`, `rust`, `react-native`, `playwright`.
- [ ] A social preview image (Settings > General).
- [ ] Protect `main`: require the CI checks and a pull request.
- [x] `CONTRIBUTING.md`, `SECURITY.md` and issue templates.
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
