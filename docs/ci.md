# CI and `vulna run`

`vulna run` plays a scenario with nobody at the panel, runs your tests against the proxy, and writes a report when they finish:

```
vulna run --target http://localhost:3000 --scenario preset:subway-tunnel \
  --report vulna-report.json --report vulna-report.md -- npx playwright test
```

It starts the proxy and the control API the way `vulna` does, with the same flags and the same `vulna.toml`, starts the scenario (which arms Vulna), and then runs the command after `--`. The command gets these variables on top of your environment:

| Variable | |
|---|---|
| `VULNA_PROXY_URL` | the proxy, such as `http://127.0.0.1:8080`. Point the app's API URL at it |
| `VULNA_PANEL_URL` | the panel, with the control API under `/api` |
| `VULNA_FRONTEND_URL` | where Vulna serves the frontend, only when it serves one (`--frontend` or `[frontend] url`) |

The addresses use `127.0.0.1` (or `[::1]`) rather than `localhost`, so a client that tries IPv6 first can't miss them, and a listener on `0.0.0.0` is given as loopback. `-p 0 --panel-port 0` lets the system pick free ports, for jobs that share a machine.

## Options

| Flag | |
|---|---|
| `-s`, `--scenario <ID>` | the scenario to play: an id from `vulna.toml`, or a preset |
| `--loop` | play it over and over until the run ends |
| `--duration <DURATION>` | stop the scenario after this long (`1500ms`, `90s`, `2m`, `1h`). Without a command, the run ends then too |
| `-r`, `--report <PATH>` | write the [session report](#session-report) here when the run ends. Repeat for more files |
| `--expect <CHECK>` | fail the run unless the report meets a [check](#checks). Repeat for more |
| `--ready-file <PATH>` | write the addresses to this file once everything listens |
| `--grace <DURATION>` | how long the command's processes get to exit after Ctrl-C before they are killed. 10 s by default |

`--scenario` can be left out when there is a command or a `--duration`; only the Rack's rules apply then, as `vulna.toml` and `--arm` set them. The scenario plays once, whatever its own `loop` says, unless you pass `--loop`. If it ends before the command does, the proxy keeps going with the Rack's rules until the command is done.

A run never writes `vulna.toml`. A test that switches a rule on through the control API changes the running proxy, and the checkout stays as it was. `--seed` makes runs repeatable: with the same requests at the same moments, probabilities, jitter and mutations come out the same.

## With a command

When the command exits, Vulna stops and exits with the command's code.

Ctrl-C, SIGTERM or SIGHUP (the terminal closing) stops the run. The command runs in a process group of its own, and Vulna passes the signal on to the whole group, so a dev server or a browser the tests started stops too.

- After Ctrl-C or SIGTERM, once the command exits, whatever it left in its group gets SIGTERM too, since a shell's background jobs ignore Ctrl-C. Whatever still runs after `--grace` gets SIGKILL, and a second Ctrl-C or SIGTERM sends it at once. Then Vulna writes the report and exits.
- When the command exits on its own and leaves processes behind in its group, they get SIGTERM, and SIGKILL after the grace period.
- The command's group isn't the terminal's, so Ctrl-C reaches it only through Vulna, and it can't read from the terminal. When Vulna's stdin is a terminal, the command's stdin is empty instead, so pass `--yes` to `npx` and the like.
- Vulna's banner, its request log and its own lines go to stderr, so the command's stdout stays its own.

## Without a command

Without a command, Vulna plays the scenario to its end and exits, or exits when the scenario is stopped through the control API. With `--duration` it runs that long, even past the scenario's end, and with `--loop` and no duration it runs until it is stopped. This is for running Vulna in the background while something else sends the traffic. Before you send any, wait for the line Vulna prints on stderr once everything listens and the scenario plays:

```
vulna: ready, playing preset:bad-deploy, proxy http://127.0.0.1:8080, panel http://127.0.0.1:8090
```

Or pass `--ready-file PATH`. Vulna writes that file at the same moment, in one go, so if it exists it can be read. It holds `proxy_url`, `panel_url`, `frontend_url` (or `null`) and `pid`. A ready file left over from an earlier run is deleted at start, and Vulna deletes its own when it stops.

```
vulna run -t http://localhost:3000 -s preset:bad-deploy --ready-file vulna-ready.json -r report.json &
until [ -f vulna-ready.json ]; do sleep 0.2; done
npm test
wait
```

`wait` waits for the scenario to end and the report to be written.

## Exit codes

| Code | When |
|---|---|
| 0 | the command exited with 0, or the run without a command ended, and every `--expect` check passed |
| 1 to 255 | the command's own code (126, 127 and 128 + N below are a shell's codes too) |
| 2 | the command line is wrong |
| 69 | the command passed, but an `--expect` check didn't |
| 70 | Vulna failed: a bad config, a port in use, an unknown scenario, a server that stopped, or a report it couldn't write |
| 126, 127 | the command couldn't be started, or wasn't found |
| 128 + N | the command was killed by signal N, or Vulna was stopped by one: 129 for SIGHUP, 130 for Ctrl-C, 143 for SIGTERM |

When more than one applies, the first in this order wins: a signal to Vulna, Vulna's own failure, the command's failure, a failed check. A command can exit with 2, 69 or 70 itself, so the report's `run.ended_by` and `run.command` say which it was. When Vulna fails before it starts serving (a bad config or a port in use), it writes no report.

## Checks

`--expect` makes the report itself pass or fail the run. `--expect 'scenario_fired>=1'` fails a run in which the scenario never touched a request, which usually means the app wasn't talking to the proxy at all. `--expect 'failed<=20'` puts a ceiling on failures. Quote checks in a shell, where `<` and `>` redirect.

The numbers are `requests`, `disturbed`, `failed`, `no_response`, `bodies_cut`, `mutated`, `connections_reset`, `scenario_fired` (requests and reset connections a scenario block fired on), `p50_ms`, `p95_ms` and `p99_ms`. The comparisons are `>=`, `<=`, `>`, `<`, `==` and `!=`. Each check goes into the report, and a failed one turns a passing command's 0 into 69.

## GitHub Actions

This job runs a Playwright suite on a flaky mobile network, played over and over: 3G, then EDGE, a 5 s outage, and 10% of downloads cut off. It writes the report to the job summary and keeps the report files as an artifact. The `vulna.toml` in your repo holds the rules and scenarios, and Playwright's `webServer` starts your app.

The job downloads the release binary for Linux and checks it against its SHA-256.

```yaml
name: E2E under Vulna

on: pull_request

jobs:
  e2e:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: actions/setup-node@v7
        with:
          node-version: 24
      - name: Install Vulna
        run: |
          name=vulna-0.1.1-x86_64-unknown-linux-gnu
          curl -fsSLO "https://github.com/MF-DEEV/vulna/releases/download/v0.1.1/$name.tar.gz"
          curl -fsSLO "https://github.com/MF-DEEV/vulna/releases/download/v0.1.1/$name.tar.gz.sha256"
          sha256sum -c "$name.tar.gz.sha256"
          tar xzf "$name.tar.gz"
          sudo install "$name/vulna" /usr/local/bin/
      - run: npm ci
      - run: npx playwright install --with-deps chromium
      - name: Tests on a flaky mobile network
        run: >
          exec vulna run --target http://localhost:3000
          --scenario preset:flaky-mobile --loop
          --expect 'scenario_fired>=1'
          --report vulna-report/report.json --report vulna-report/report.md
          --report vulna-report/junit.xml --report vulna-report/requests.har
          -- npx playwright test
      - name: Vulna report
        if: always()
        run: |
          if [ -f vulna-report/report.md ]; then
            cat vulna-report/report.md >> "$GITHUB_STEP_SUMMARY"
          fi
      - uses: actions/upload-artifact@v7
        if: always()
        with:
          name: vulna-report
          path: vulna-report/
          if-no-files-found: ignore
```

The step fails when a test fails (with the runner's own exit code), when the scenario never touched a request (69), or when Vulna itself fails (70). The report is written in each of those cases. Only a Vulna that can't start (a bad config, a port in use) leaves none, which is why the summary step checks for the file.

The step `exec`s Vulna because a cancelled job signals only the step's shell. With `exec`, that shell is Vulna, which passes the signal on, so the tests and whatever they started stop too and the report is still written.

With the [Playwright helper](test-helpers.md#playwright), the tests attach to this Vulna through `VULNA_PANEL_URL` and can switch rules for a single test, and the report covers all of them. `--report vulna-report/junit.xml` gives a CI system that reads JUnit a test case for the run and one for each check. This repo's own CI runs the same kind of step against the [test shop](../examples/shop/README.md) and checks the report it writes.

## Session report

From the moment it starts, Vulna keeps a tally of the traffic: how many requests there were and what happened to them, by endpoint and by rule, and which scenario blocks were on when. The totals hold however long the run goes, since they don't come from the request log, which keeps only the last 5000 requests. `vulna run --report` writes the report when the run ends, and `GET /api/report` serves it at any time, as JSON or with `?format=markdown` or `?format=junit`.

`--report` takes the format from the file's extension: `.json`, `.md`, `.xml` for JUnit, or `.har` for the request log as [HAR](panel.md#har-export). For a path without one, put the format in front: `json:`, `md:`, `junit:` or `har:`. Folders that don't exist yet are created.

- JSON is for scripts, and its schema is below.
- Markdown is for people and for a GitHub job summary (`cat vulna-report.md >> "$GITHUB_STEP_SUMMARY"`). It has a table of totals, the checks, the scenario timeline and the rules that fired, with the endpoints, the slowest requests and the failed ones folded away under them.
- JUnit XML is for CI systems that show test results. A `run` test case fails when the run went wrong for any reason other than a failed check (the command failed, Vulna failed, or it was stopped), each `--expect` check is a test case of its own, the totals are properties, and the Markdown report is the suite's output. From `/api/report` it has a single passing `session` case.
- HAR holds the last 5000 requests, with their full URLs, queries included, and the other reports name the file.

A request counts as failed when the app didn't get a whole, good answer: no response at all, a 5xx, a 4xx a module sent, or a body that broke off. A 404 from your API isn't a failure. A connection an Offline rule resets as a whole carries no request Vulna could read, so it counts in `connections_reset` and not in `failed`; `--expect 'connections_reset<=0'` catches those. A request is counted once its body ends. One still arriving when the report is made counts as it stands, and `totals.in_flight` says how many there were. Paths in the report never carry their query, which may hold tokens.

### JSON schema

Version 1. The TypeScript type is `SessionReport` in `panel/src/bindings`.

| Field | |
|---|---|
| `report_version` | `1`. It goes up when a field changes meaning or goes away; new fields can appear without it |
| `vulna_version`, `run_id` | the version, and the `run_id` of `/api/status` that event `seq` numbers belong to |
| `started_at_ms`, `ended_at_ms` | Unix time in milliseconds. Every other time ending in `_ms` (`at_ms`, `start_ms`, `end_ms`) counts from `started_at_ms` |
| `seed` | the global seed, or `null` |
| `totals` | `requests`, `disturbed` (a module fired), `scenario_fired`, `failed`, `no_response`, `bodies_cut`, `bodies_abandoned` (the app stopped reading), `mutated`, `connections_reset` (by an Offline rule, not counted as requests), `in_flight`, `injected_ms` (delay Vulna added), `statuses` as `[{"status": 200, "count": 7}]`, and `latency` with `p50_ms`, `p95_ms`, `p99_ms` and `max_ms`, from the request to the end of its body. Percentiles are within about 2%, or a few hundredths of a millisecond for the fastest requests |
| `endpoints` | by `method` and `route`, busiest first, with `requests`, `disturbed`, `failed`, `no_response`, `statuses` and `latency`. A route is the path without its query, with numeric, UUID and long hex segments as `:id`. Past 500 routes, the rest share a row with method `*` and route `(other)` |
| `rules` | each rule that fired, most first: `rule_id`, `module`, `scenario` (the block, as in events) for a rule a scenario turned on, `fired`, and `failed` for how many of those requests failed |
| `plays` | each scenario played: `scenario`, `name`, `start_ms`, `end_ms` (`null` while it plays) and `passes` |
| `timeline` | each stretch a block was on: `scenario`, `block` (from 0), `pass` (from 0), `name`, `track`, `module` for its own disturbance or `rules` for Rack rules, `start_ms`, `end_ms` (`null` while it is on) and `fired`. The first 1000; `timeline_omitted` counts the rest |
| `slowest`, `failures` | the 10 slowest requests, and the first 50 failed ones. Each has `seq`, `at_ms`, `method`, `path`, `status` (`null` without a response), `upstream_status`, `duration_ms`, `injected_ms`, `body` (`complete`, `failed`, `abandoned` or `streaming`), `applied` as in events, and `error` |
| `run` | `null` except from `vulna run`: `scenario`, `ended_by` (`command`, `scenario` for one that played to its end, `stopped` for one stopped or deleted through the control API, `duration`, `signal` or `error`), `command` with its exit `code` or the `signal` that killed it, `checks` with `expect`, `actual` and `passed`, `exit_code`, and `har`, the HAR file's path |
