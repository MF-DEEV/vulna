<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/vulna-logo-readme.svg" />
    <img alt="Vulna" src="brand/vulna-logo-readme-light.svg" width="260" />
  </picture>
</p>

# Vulna documentation

Start with [Getting started](getting-started.md). It takes you from building Vulna to a first broken request, and `vulna --demo` lets you try it before your own app is connected.

## Guides

- [Getting started](getting-started.md): install, try it on the built-in demo app, run Vulna in front of your API, break a request, keep the rules in a file.
- [Web apps](web.md): where to point a browser app, CORS, server-side calls, dev server proxies, several APIs.
- [Mobile apps](mobile.md): Android emulators and phones over USB, the iOS Simulator, a phone over Wi-Fi.
- [Scenarios](scenarios.md): timelines of disturbances, the presets, the Scenarios tab, sharing a scenario.
- [Device view](device-view.md): your app's screen next to its traffic, in a frame, a Chromium, an Android mirror or an iOS Simulator.
- [CI and `vulna run`](ci.md): a scenario around your tests, exit codes, checks, GitHub Actions, the session report.
- [Test helpers](test-helpers.md): the TypeScript client, the Playwright fixture and the Detox hooks.
- [The panel](panel.md): the first-run tour, the Monitor, the Rack, the keyboard, body capture and HAR export.

## Reference

- [Rules and modules](rules.md): matching, how rules combine, and every module's settings.
- [Configuration](configuration.md): `vulna.toml`, the flags and environment variables, and what the panel writes back.
- [Control API](control-api.md): every endpoint, the live feed and the errors.
- [Troubleshooting and FAQ](troubleshooting.md).

## Elsewhere

- [Halftone](../examples/shop/README.md), the test shop the end-to-end tests and most recordings break.
- [The plan](PLAN.md): what Vulna is for, how it's built, and the roadmap.
- [Launch checklist](LAUNCH.md): what's left to do by hand for the first release.
- [The README's recordings](media/README.md): which scene records each feature, and how to record it again.
