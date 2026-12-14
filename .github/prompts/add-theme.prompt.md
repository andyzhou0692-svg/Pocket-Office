---
mode: agent
description: "Add a new color theme to pixtuoid"
---

# Add a new theme

Add a new color theme named `${input:name}` to pixtuoid.

1. Read an existing theme for the full field set — e.g.
   `crates/pixtuoid-scene/src/theme/dracula.rs`. A theme is a `pub static Theme`
   with ~90 color roles across **9** groups (including `ApplianceColors` for the
   vending machine / printer / coat rack, and `SourceColors` for the per-CLI
   dashboard badge hues).
2. Create `crates/pixtuoid-scene/src/theme/<name>.rs` defining
   `pub static <NAME>: Theme = Theme { ... }`. Fill **every** field — each
   appliance/UI color must be supplied; never fall back to the normal palette
   (corridor appliances rendered wrong until each theme supplied its own set).
3. Register it: add the `mod` in `theme/mod.rs`, append `&<NAME>` to the
   `ALL_THEMES` slice, and make sure `theme_by_name()` resolves the kebab-case
   name.
4. For a public theme, add a CLI choice in `PublicTheme` and a matching
   `site/src/themes.json` row (case-sensitive ID plus presentation fields).
   Update the public-theme bridge test in `theme/mod.rs`. The gallery exposes
   `200West` and `waterfront`; other registry entries are dormant. For a new
   still, add its job to `scripts/media.json` and its variant to
   `site/src/showcase.json`; generate the image and run `just gen-check`.
5. Each palette key must map to a **unique RGB** — the renderer recolors by RGB
   equality (`recolor_frame`); duplicate keys collide.
6. Run `just test`. The `appliance_palette_is_legible_for_every_theme` guard and
   the theme snapshot tests must pass; update insta snapshots if the theme list
   changed.
7. Visually verify: build and render the `snapshot` example, then eyeball the new
   theme's office (see `.claude/skills/beautify-decoration/SKILL.md`).

Follow `.github/instructions/rust.instructions.md` and the theme notes in
`crates/pixtuoid/src/tui/CLAUDE.md`.
