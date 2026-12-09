## Vulna report

A session of 1m 05s.

| Requests | Disturbed | Failed | No response | Reset connections | Bodies cut | Mutated | p50 | p95 | p99 | Max |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1868 | 651 (34.9%) | 184 | 184 | 221 | 0 | 0 | 0.3 ms | 2.2 s | 5.3 s | 5.9 s |

Statuses: 200 × 1684. Vulna added 47.9 s of delay. Connections an Offline rule reset as a whole are counted apart from requests.

### Scenario timeline

| From | To | Block | Track | Turns on | Fired |
|---:|---:|---|---|---|---:|
| 0:30.0 | 0:40.0 | tunnel `preset:subway-tunnel/1` | network | offline | 221 |
| 0:40.0 | 1:00.0 | 3G `preset:subway-tunnel/2` | network | bandwidth | 651 |

### Rules that fired

| Rule | Module | Fired | Failed |
|---|---|---:|---:|
| `preset:subway-tunnel/2` | bandwidth | 651 | 184 |
| `preset:subway-tunnel/1` | offline | 221 | 221 |

<details><summary>Endpoints (31)</summary>

| Endpoint | Requests | Disturbed | Failed | Statuses | p95 | Max |
|---|---:|---:|---:|---|---:|---:|
| `GET /api/products` | 377 | 159 | 0 | 200 × 377 | 918 ms | 1.2 s |
| `GET /img/low-sun-thumb.png` | 119 | 45 | 4 | 200 × 115, none × 4 | 2.8 s | 5.9 s |
| `GET /img/dusk-bands-thumb.png` | 118 | 44 | 4 | 200 × 114, none × 4 | 2.8 s | 5.9 s |
| `GET /img/tide-03-thumb.png` | 118 | 44 | 4 | 200 × 114, none × 4 | 2.8 s | 5.9 s |
| `GET /img/dune-study-thumb.png` | 115 | 41 | 15 | 200 × 100, none × 15 | 2.8 s | 5.9 s |
| `GET /img/halftone-sun-thumb.png` | 115 | 41 | 5 | 200 × 110, none × 5 | 2.7 s | 5.6 s |
| `GET /img/first-light-thumb.png` | 113 | 39 | 13 | 200 × 100, none × 13 | 2.8 s | 5.9 s |
| `GET /img/field-grid-thumb.png` | 109 | 35 | 21 | 200 × 88, none × 21 | 635 ms | 1.2 s |
| `GET /img/orbit-thumb.png` | 107 | 33 | 19 | 200 × 88, none × 19 | 635 ms | 1.2 s |
| `GET /img/blue-dots-thumb.png` | 106 | 32 | 32 | 200 × 74, none × 32 | 1.0 ms | 119 ms |
| `GET /img/night-rings-thumb.png` | 105 | 31 | 30 | 200 × 75, none × 30 | 0.8 ms | 1.1 s |
| `GET /img/tile-rhythm-thumb.png` | 92 | 18 | 18 | 200 × 74, none × 18 | 0.6 ms | 61 ms |
| `GET /img/signal-bands-thumb.png` | 91 | 17 | 17 | 200 × 74, none × 17 | 0.4 ms | 62 ms |
| `GET /api/products/dusk-bands` | 12 | 6 | 0 | 200 × 12 | 596 ms | 596 ms |
| `GET /api/products/dusk-bands/reviews` | 12 | 6 | 0 | 200 × 12 | 411 ms | 411 ms |
| `GET /api/products/field-grid` | 12 | 6 | 0 | 200 × 12 | 688 ms | 688 ms |
| `GET /api/products/field-grid/reviews` | 12 | 6 | 0 | 200 × 12 | 410 ms | 410 ms |
| `GET /api/products/halftone-sun` | 12 | 6 | 0 | 200 × 12 | 741 ms | 741 ms |
| `GET /api/products/halftone-sun/reviews` | 12 | 6 | 1 | 200 × 11, none × 1 | 304 ms | 304 ms |
| `GET /api/products/night-rings` | 12 | 5 | 0 | 200 × 12 | 502 ms | 502 ms |
| `GET /api/products/night-rings/reviews` | 12 | 5 | 0 | 200 × 12 | 503 ms | 503 ms |
| `GET /img/dusk-bands.png` | 12 | 6 | 0 | 200 × 12 | 1.2 s | 1.2 s |
| `GET /img/field-grid.png` | 12 | 6 | 0 | 200 × 12 | 997 ms | 997 ms |
| `GET /img/halftone-sun.png` | 12 | 6 | 1 | 200 × 11, none × 1 | 961 ms | 961 ms |
| `GET /img/night-rings.png` | 12 | 5 | 0 | 200 × 12 | 1.1 s | 1.1 s |
| `GET /api/products/orbit` | 7 | 1 | 0 | 200 × 7 | 595 ms | 595 ms |
| `GET /api/products/orbit/reviews` | 7 | 1 | 0 | 200 × 7 | 198 ms | 198 ms |
| `GET /img/orbit.png` | 7 | 1 | 0 | 200 × 7 | 255 ms | 255 ms |
| `GET /api/products/tide-03` | 6 | 0 | 0 | 200 × 6 | 0.4 ms | 0.4 ms |
| `GET /api/products/tide-03/reviews` | 6 | 0 | 0 | 200 × 6 | 0.5 ms | 0.5 ms |
| `GET /img/tide-03.png` | 6 | 0 | 0 | 200 × 6 | 40 ms | 40 ms |

</details>

<details><summary>Slowest requests</summary>

| At | Request | Status | Took | What happened |
|---:|---|---|---:|---|
| 0:58.6 | `GET /img/low-sun-thumb.png` | 200 | 5.9 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.6 | `GET /img/tide-03-thumb.png` | 200 | 5.9 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.6 | `GET /img/dune-study-thumb.png` | 200 | 5.9 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.6 | `GET /img/first-light-thumb.png` | 200 | 5.9 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.6 | `GET /img/dusk-bands-thumb.png` | 200 | 5.9 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.7 | `GET /img/dusk-bands-thumb.png` | 200 | 5.8 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.7 | `GET /img/tide-03-thumb.png` | 200 | 5.8 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.7 | `GET /img/dune-study-thumb.png` | 200 | 5.8 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.7 | `GET /img/low-sun-thumb.png` | 200 | 5.8 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |
| 0:58.7 | `GET /img/first-light-thumb.png` | 200 | 5.8 s | throttled 3G `preset:subway-tunnel/2`, app stopped reading |

</details>

<details><summary>Failed requests (the first 50 of 184)</summary>

| At | Request | Status | Took | What happened |
|---:|---|---|---:|---|
| 0:41.3 | `GET /img/night-rings-thumb.png` | none | 0.6 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.3 | `GET /img/tile-rhythm-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.3 | `GET /img/blue-dots-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.3 | `GET /img/dune-study-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/dune-study-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/field-grid-thumb.png` | none | 0.6 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/first-light-thumb.png` | none | 0.9 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/tile-rhythm-thumb.png` | none | 0.7 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/signal-bands-thumb.png` | none | 1.0 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:41.7 | `GET /img/blue-dots-thumb.png` | none | 2.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.5 | `GET /img/first-light-thumb.png` | none | 0.0 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.5 | `GET /img/dune-study-thumb.png` | none | 0.3 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.5 | `GET /img/night-rings-thumb.png` | none | 0.8 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.5 | `GET /img/tile-rhythm-thumb.png` | none | 0.3 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/dune-study-thumb.png` | none | 0.4 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/signal-bands-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/first-light-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/tile-rhythm-thumb.png` | none | 0.8 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/blue-dots-thumb.png` | none | 2.3 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/night-rings-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/blue-dots-thumb.png` | none | 0.3 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/tile-rhythm-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/signal-bands-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.8 | `GET /img/first-light-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.9 | `GET /img/blue-dots-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.9 | `GET /img/tile-rhythm-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.9 | `GET /img/night-rings-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.9 | `GET /img/first-light-thumb.png` | none | 0.3 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:42.9 | `GET /img/dune-study-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:44.9 | `GET /img/blue-dots-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:44.9 | `GET /img/night-rings-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:44.9 | `GET /img/tile-rhythm-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:44.9 | `GET /img/field-grid-thumb.png` | none | 0.7 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:44.9 | `GET /img/orbit-thumb.png` | none | 0.7 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:45.8 | `GET /img/blue-dots-thumb.png` | none | 0.4 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:45.8 | `GET /img/field-grid-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:45.8 | `GET /img/orbit-thumb.png` | none | 0.6 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:45.8 | `GET /img/night-rings-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.0 | `GET /img/orbit-thumb.png` | none | 0.6 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.0 | `GET /img/signal-bands-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.0 | `GET /img/field-grid-thumb.png` | none | 0.9 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.0 | `GET /img/blue-dots-thumb.png` | none | 0.4 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.0 | `GET /img/tile-rhythm-thumb.png` | none | 0.5 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.2 | `GET /img/blue-dots-thumb.png` | none | 0.6 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.2 | `GET /img/night-rings-thumb.png` | none | 0.8 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.2 | `GET /img/tile-rhythm-thumb.png` | none | 0.2 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.3 | `GET /api/products/halftone-sun/reviews` | none | 89 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.3 | `GET /img/halftone-sun.png` | none | 89 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.8 | `GET /img/blue-dots-thumb.png` | none | 0.1 ms | throttled 3G `preset:subway-tunnel/2` |
| 0:46.8 | `GET /img/night-rings-thumb.png` | none | 0.4 ms | throttled 3G `preset:subway-tunnel/2` |

</details>

