# Vulna's logo

The mark is a sphere of particles, like the one on the panel's Monitor, with a ring around it in three rows and a gap after the inner one. Ring particles behind the sphere are hidden; the ones in front cut a small gap into it, so the ring reads as passing in front. The wordmark is `vulna` in rounded letters drawn as a dashed outline.

`scripts/brand/generate.py` draws every file here and the copies the panel, the landing page and the demo app use. Nothing in them is hand-edited: change the script and run it again.

```
pip install shapely
python3 scripts/brand/generate.py
```

## Files

| File                          | What it is                                                                                 |
| ----------------------------- | ------------------------------------------------------------------------------------------ |
| `vulna-logo.svg`              | Mark and wordmark, cyan (`#72e6ee`), for dark backgrounds, drawn for about 72 px of height |
| `vulna-logo-dark.svg`         | The same in ink (`#131419`), for light backgrounds                                         |
| `vulna-logo-white.svg`        | The same in white                                                                          |
| `vulna-logo-readme.svg`       | The README header on GitHub's dark theme                                                   |
| `vulna-logo-readme-light.svg` | The README header on GitHub's light theme, in a darker teal (`#1d8c96`)                    |
| `vulna-mark.svg`              | The mark alone, cyan; `-dark` and `-white` as above                                        |
| `vulna-mark-small.svg`        | Fewer, bigger particles for 16 to 48 px                                                    |
| `favicon.svg`                 | The small mark on a dark rounded square                                                    |

The outline and its dashes are sized for the height a file is shown at, so a logo drawn for 72 px looks too fine at 30 px. The panel, the site and the demo app use a 36 px cut with fewer particles (`panel/src/assets/brand/logo.svg`, `site/src/assets/logo.svg`, `crates/vulna-cli/demo/logo.svg`).

Below about 48 px, use the mark without the wordmark, and the small mark below 32 px.
