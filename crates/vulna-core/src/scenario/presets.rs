//! Built-in scenarios. They are read-only; copy one under a new id to change it.

use std::sync::LazyLock;

use super::ScenarioConfig;

const PRESETS: &str = r#"
[[scenario]]
id = "preset:subway-tunnel"
name = "Subway tunnel"
description = "30 s of a good connection, 10 s with no network at all, then 20 s of 3G while the phone reconnects."

[[scenario.block]]
name = "tunnel"
track = "network"
start_ms = 30000
duration_ms = 10000
module = "offline"

[[scenario.block]]
name = "3G"
track = "network"
start_ms = 40000
duration_ms = 20000
module = "bandwidth"
profile = "3g"

[[scenario]]
id = "preset:black-friday"
name = "Black Friday"
description = "Traffic piles up: responses slow down, then the API starts rate limiting with 429s."

[[scenario.block]]
name = "busy"
track = "network"
start_ms = 0
duration_ms = 20000
module = "latency"
delay_ms = 400
jitter_ms = 150

[[scenario.block]]
name = "overloaded"
track = "network"
start_ms = 20000
duration_ms = 40000
module = "latency"
delay_ms = 1500
jitter_ms = 500

[[scenario.block]]
name = "rate limited"
track = "api"
start_ms = 20000
duration_ms = 40000
probability = 30
module = "error"
status = 429
body = '{"error":"Too Many Requests","status":429}'

[[scenario]]
id = "preset:bad-deploy"
name = "Bad deploy"
description = "The backend restarts with 503s, then throws random 502s on cold caches before it settles."

[[scenario.block]]
name = "restarting"
track = "api"
start_ms = 0
duration_ms = 10000
module = "error"
status = 503

[[scenario.block]]
name = "random 502s"
track = "api"
start_ms = 10000
duration_ms = 30000
probability = 20
module = "error"
status = 502

[[scenario.block]]
name = "cold caches"
track = "network"
start_ms = 10000
duration_ms = 30000
module = "latency"
delay_ms = 300
jitter_ms = 200

[[scenario]]
id = "preset:flaky-mobile"
name = "Flaky mobile"
description = "A phone on the move: 3G that drops to EDGE, a short outage, and downloads that break off now and then."
length_ms = 60000

[[scenario.block]]
name = "3G"
track = "network"
start_ms = 0
duration_ms = 20000
module = "bandwidth"
profile = "3g"

[[scenario.block]]
name = "EDGE"
track = "network"
start_ms = 20000
duration_ms = 10000
module = "bandwidth"
profile = "edge"

[[scenario.block]]
name = "no signal"
track = "network"
start_ms = 30000
duration_ms = 5000
module = "offline"

[[scenario.block]]
name = "3G again"
track = "network"
start_ms = 35000
duration_ms = 25000
module = "bandwidth"
profile = "3g"

[[scenario.block]]
name = "cut downloads"
track = "api"
start_ms = 0
duration_ms = 60000
probability = 10
module = "drop"
mode = "mid_body"

[[scenario]]
id = "preset:bad-data"
name = "Bad data"
description = "The API keeps answering, but a third of its JSON comes back with nulls, wrong types and missing keys."

[[scenario.block]]
name = "corrupt JSON"
track = "data"
start_ms = 0
duration_ms = 30000
probability = 30
module = "mutate"
mutations = ["null", "wrong_type", "missing_key", "empty_array"]
rate = 10
"#;

static ALL: LazyLock<Vec<ScenarioConfig>> = LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    struct Presets {
        scenario: Vec<ScenarioConfig>,
    }
    toml::from_str::<Presets>(PRESETS)
        .expect("the built-in presets parse")
        .scenario
});

/// Every preset, in the order the panel lists them.
#[must_use]
pub fn all() -> &'static [ScenarioConfig] {
    &ALL
}

/// The preset with `id`.
#[must_use]
pub fn get(id: &str) -> Option<&'static ScenarioConfig> {
    ALL.iter().find(|s| s.id == id)
}
