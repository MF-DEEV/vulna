# Scenarios

A scenario changes which disturbances are on as time passes, so you can replay a bad commute or a bad deploy instead of flipping modules by hand. It lays blocks out on three tracks, `network`, `api` and `data`. Each block is on from `start_ms` for `duration_ms`, and either carries a disturbance of its own, written like a [rule](rules.md) without `id` and `enabled`, or turns on Rack rules by id.

Scenarios live in `vulna.toml` next to the rules they use, so one file holds everything the team shares, and a reference to a missing rule is caught when the file loads.

```toml
[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
status = 500
enabled = false

[[scenario]]
id = "ride"
name = "Morning commute"
description = "Good signal, a tunnel, then 3G."
loop = true
length_ms = 70000
seed = 3

[[scenario.block]]
name = "tunnel"
track = "network"
start_ms = 30000
duration_ms = 10000
module = "offline"

[[scenario.block]]
track = "network"
start_ms = 40000
duration_ms = 20000
module = "bandwidth"
profile = "3g"
path = "/api/**"

[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 60000
rules = ["orders-500"]
```

## Keys

| Key | Default | |
|---|---|---|
| `id` | required | the same characters as a rule id. `preset:` is reserved for the presets |
| `name` | none | shown in the panel, up to 80 characters |
| `description` | none | up to 500 characters |
| `loop` | `false` | start over after the end |
| `length_ms` | the end of the last block | up to a day, and no shorter than the last block's end |
| `seed` | the global `seed` | up to 9,007,199,254,740,991, see [Dice](#dice) |

Each `[[scenario.block]]` takes:

| Key | Default | |
|---|---|---|
| `name` | none | a label, and what `waitForBlock` and the report call it |
| `track` | required | `network`, `api` or `data` |
| `start_ms` | required | up to a day |
| `duration_ms` | required | 1 to 86,400,000 (a day). A block has to end within a day too |
| `rules` | | Rack rules to turn on, by id, at least one and each once |
| `module` and its keys | | a disturbance of its own, with `method`, `path`, `header` and `probability` as on a rule (`**` and 100 by default) |

A block has either `rules` or a `module`. Blocks on one track may not overlap, but blocks on different tracks can. Any module can go on any track; the tracks only lay the timeline out. A block that references rules fires them while it is on, even when they are switched off in the Rack, and a Rack rule can't be deleted or renamed while a scenario uses it.

Errors name the scenario, the block (counted from 1) and the field:

```
scenario `ride`, block 2: `duration_ms` must be within 1..=86400000, got 0
```

## How blocks and the Rack combine

While a scenario plays, the blocks under the playhead come before the Rack's rules, as if they sat at the top of the list. The usual rule still holds: at most one rule of each module type fires on a request, and the types combine.

- A block that fires on a request beats a Rack rule of the same type, and the Rack's other types keep working.
- If the block doesn't match the request, or loses its probability roll, a Rack rule of that type still gets its turn.
- Between two active blocks of the same type, the one on the upper track goes first (`network`, then `api`, then `data`).
- A rule that both an active block and the Rack hold rolls once, as the block's.

The log names the block a disturbance came from. A block's own disturbance fires as `ride/2` (the scenario and the block number from 1), and a Rack rule that a block turned on is logged as `orders-500 via ride/3`. In the control API, each fired rule in an event's `applied` list carries a `scenario` field with the scenario, the block's index in the `block` list (from 0) and its track.

## Playing

Play from the Scenarios tab, from the ⌘K palette, with `vulna run --scenario` (see [CI](ci.md)), or through the control API.

- Pressing play arms Vulna if it is SAFE, since playing a scenario is asking for its disturbances. Vulna stays armed when the scenario stops or ends.
- Turning SAFE on pauses the scenario where it is, so arming again doesn't skip ahead, and resuming arms Vulna again.
- A paused scenario holds its position, and the blocks under the playhead stay on. Stop it to turn them off.
- Without `loop`, a scenario stops at its end.
- You can move the playhead while it plays or while it is paused, and edit, rename or delete the scenario as it plays. An edit or a rename keeps the playhead where it was. If the edit makes the scenario end before the playhead, a looping scenario wraps around into a later pass, and one that doesn't loop stops. A deleted scenario stops.

## Dice

Probabilities, jitter and Mutate changes in a scenario roll from the scenario's own dice. With a `seed` on the scenario, or the global `seed`, the dice start from the same place when the scenario starts, at the start of every pass when it loops, and when the playhead moves. The same requests at the same moments then get the same answers. Each pass rolls differently from the one before.

## Presets

Vulna ships read-only presets. To change one, save a copy under your own id.

| Preset | What happens |
|---|---|
| `preset:subway-tunnel` | 30 s of a good connection, 10 s offline, then 20 s of 3G |
| `preset:black-friday` | 20 s of slow responses, then 40 s much slower, with 30% of requests answered 429 |
| `preset:bad-deploy` | 10 s of 503s while the backend restarts, then 30 s of random 502s (20%) and slow responses |
| `preset:flaky-mobile` | 3G, EDGE and a 5 s outage over a minute, with 10% of downloads cut off |
| `preset:bad-data` | 30 s in which 30% of JSON responses come back corrupted |

`curl localhost:8090/api/presets` lists them with their blocks.

## The Scenarios tab

The Scenarios tab lists your scenarios and the presets, each with a small map of its tracks and blocks. The one you pick gets a player and a timeline, with a row per track, a ruler and a playhead.

The player has Play, Pause, Stop and a Loop switch. It shows whether the scenario is playing, where the playhead is, how many blocks are on, and how often each track fired in the last 10 s, with a particle sphere that flares when one of its blocks fires. The cue list has every block's start and end in time order, with the last one the playhead passed marked. Picking a cue moves the playhead there and opens its block; a block that ends with the scenario only opens.

- Play starts from the marker on the ruler. Click or drag the ruler to move the marker, or the playhead while the scenario plays.
- Drag a block to move it, along its track or onto another, and drag its edges to change when it starts and ends. Blocks snap to a tenth of a second and never overlap: a block stops at its neighbour, or lands on the far side when you drag it well past it. Blocks narrower than 40 px hide their edge handles; resize those with the keyboard or in the inspector.
- The + next to a track adds a block at the playhead, and so does double-clicking an empty part of a track.
- Pick a block to edit it below the timeline: its name, start, length and track, and what it turns on. That is either a module, with the same controls as in the Rack, or Rack rules picked by id.
- Edits save as you make them, like the Rack's. A refused edit shows its reason next to the field and marks the block `not saved`.
- Presets are read-only. "Save a copy to edit" makes one of your own.
- "Scenario settings" holds the name, the id (renaming keeps it playing), a description, an optional length and a seed.
- The Loop switch saves `loop` on your own scenarios. On a preset, it applies to this run only.
- Blocks under the playhead turn cyan and say `on`. The block you picked has a lime outline.

With the keyboard:

- Tab to a block. The arrows move it by a second (by a tenth with Alt).
- Shift with the arrows moves its end, and Shift+Alt its start.
- Up and down move it to another track.
- Delete or Backspace, pressed twice, removes it.
- The ruler takes the arrows, Page Up/Down, Home and End.

The Monitor shows the scenario that is playing: where its playhead is, which blocks are on, and a dashed line with a label on the chart wherever its blocks changed.

## Sharing a scenario

TOML (or JSON) next to the scenario's name in the Scenarios tab downloads a scenario together with the Rack rules its blocks use, as `[[rule]]` and `[[scenario]]` tables you could paste into a `vulna.toml`. Presets export the same way.

"Import a file" takes such a file in either format, or a whole `vulna.toml` with one `[[scenario]]` (its other settings stay out), and adds the scenario and the rules it uses in one step. Either all of it goes in, or nothing does.

- A rule the Rack already has with the same settings is used as it is. A new one is added switched off. It fires inside its blocks either way, and turning it on in the Rack stays your choice.
- Rules in the file that the scenario doesn't use are left out.
- A preset comes in as a scenario of your own, under its id without `preset:`.
- Importing a scenario you already have, unchanged, changes nothing.
- When the scenario's id, or a rule's id, is taken by something different, the import is refused with a 409. "Import under new ids" then takes the next free ones (`ride-2`, `orders-500-2`), and the scenario's references follow.
- A file that isn't a scenario, or a block that uses a rule neither the file nor the Rack has, gets a 422.

The same from a script:

```
curl -o ride.toml localhost:8090/api/scenarios/ride/export
curl -X POST localhost:8090/api/import -H 'content-type: application/json' \
  --data "$(jq -Rs '{text: .}' ride.toml)"
```
