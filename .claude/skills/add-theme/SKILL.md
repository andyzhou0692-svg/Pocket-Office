---
name: add-theme
version: 1.0.0
description: "Add a new color theme to pixtuoid (a full ~90-role palette across 9 groups, rendered into the office). Use when the user says 'add a <name> theme', 'new color scheme', or 'port <palette> to pixtuoid'. Orchestrates the Rust registration PLUS the two steps agents miss — the site manifest bridge test and the committed-media regen."
metadata:
  scope: "pixtuoid repo only"
---

# add-theme (v1)

A theme is a `pub static Theme` with ~90 color roles across **9** groups
(surface, office, lighting, furniture, effects, ui, tool_glow, `ApplianceColors`
for corridor appliances, and `SourceColors` for per-CLI dashboard badge hues).
Every field must be supplied — corridor appliances render wrong until each theme
provides its own set.

## When to use

- "Add a `<name>` theme" / "new color scheme" / "port `<palette>`".

## The checklist

Full current steps: **[`.github/prompts/add-theme.prompt.md`](../../../.github/prompts/add-theme.prompt.md)**
+ the theme notes in [`crates/pixtuoid/src/tui/AGENTS.md`](../../../crates/pixtuoid/src/tui/AGENTS.md).
Read an existing theme (e.g. `crates/pixtuoid-scene/src/theme/dracula.rs`) for the
full field set, then:

1. Create `crates/pixtuoid-scene/src/theme/<name>.rs` — fill EVERY field; never
   fall back to the normal palette.
2. Register: `mod` in `theme/mod.rs`, append `&<NAME>` to `ALL_THEMES`,
   `theme_by_name()` resolves the kebab-case name.
3. **Each palette key must map to a UNIQUE RGB** — the renderer recolors by RGB
   equality (`recolor_frame`); duplicate keys collide silently.

## The two steps agents miss (both have teeth)

- **`site/src/themes.json` row** — match the public CLI choice's case-sensitive
  ID and update the public-theme bridge test in `theme/mod.rs`. Only the
  public choices (`200West` and `waterfront`) belong in the gallery; dormant
  entries in `ALL_THEMES` are not available from the CLI.
- **Gallery still** — `scripts/media.json` defines the render job and
  `site/src/showcase.json` references its output. Run
  `just gen-media --only site --jobs <job-id>`, inspect the PNG, and verify
  the checked-in image with `just gen-check`.

(Full step list + field details: `add-theme.prompt.md` + the tui `AGENTS.md` theme
notes — this skill headlines the two teeth steps agents miss.)

## Finish

- `just test` — `appliance_palette_is_legible_for_every_theme` + the snapshot
  tests must pass; update insta snapshots if the theme list changed.
- **Visually verify** — render the `snapshot` example and eyeball the office (see
  the `beautify-decoration` skill); a palette that passes the legibility guard can
  still read badly.
- `just preflight`, then the **two-lens-review** skill (a theme is public-facing —
  add the editorial/film-critic lens for the rendered stills).
