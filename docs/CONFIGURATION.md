# Configuration

Pocket Office looks for `~/.config/pocket-office/config.toml` first (or
`$XDG_CONFIG_HOME/pocket-office/config.toml`). If only the older
`pixtuoid/config.toml` exists under the same config directory, the app keeps
using that file in place. If both exist, the Pocket Office file wins; the app
does not merge them or overwrite the other file. **Every user setting is
optional** — omit a key to use its default. CLI flags override the file
where documented. The default desktop view is the illustrated 200West office.

## Example

```toml
max-desks = 8
# Uncommenting this switches the regular desktop office to custom sprite art.
# pack-dir = "~/.config/pixtuoid/packs/robot"

# Display-only aliases. The Codex root alias names Vivian. The reserved tom,
# amy, jess and alison keys name persistent office residents.
[agent-names]
"cx·secondbrain-os" = "Vivian"
tom = "Tom (Head of IBD)"
amy = "Amy (Head of IR)"
jess = "Jess (Head of Strategy)"
alison = "Alison"

# Real subagents prefer an available named resident using small local keyword
# rules, then fall back to the recurring roster. The rules use no model tokens
# and never change the real task. Every active and waiting agent renders;
# idle coworkers fill only the seats needed to keep at least eight visible.

# Optional TUI-only furniture position overrides. Coordinates are scene pixels.
[[layout.positions]]
floor = 0
item = "lounge.floor-lamp"
x = 118
y = 34

# One stanza per pet. Omit the whole section to show all pets with default
# names; use `pets = []` to disable all pets. `name` is optional (shown in
# the pet's hover tooltip). Keep [[pets]] last — it's a table section.
[[pets]]
kind = "cat"
name = "Whiskers"   # optional — omit for "Office Cat"

[[pets]]
kind = "dog"        # name omitted → "Office Dog"
```

## User settings (safe to edit)

| Key | Default | Description |
|-----|---------|-------------|
| `max-desks` | auto | Cap desks per terminal floor (≥ 1; `0` is ignored with a warning). If unset, the terminal size determines capacity. Has no effect on the desktop window. |
| `pack-dir` | — | Custom sprite pack directory; supports `~` expansion. Applies to the terminal and regular desktop window. Omit it for the illustrated desktop office. See [Custom sprite packs](#custom-sprite-packs). |
| `[agent-names]` | none | Display-only aliases from a raw Pixtuoid root label to its shown name. The reserved `tom`, `amy`, `jess`, and `alison` keys name persistent residents. Real subagents can carry one of those names through completion using local zero-token keyword preferences; overflow uses the recurring roster. |
| `[[layout.positions]]` | procedural layout | Reposition one existing furniture or decor item on one TUI floor. See [Layout positions](#layout-positions). |
| `[[pets]]` | all kinds, default names | One stanza per pet. `kind` (`"cat"`/`"dog"`) is required; `name` is optional (the hover-tooltip label, default `Office Cat`/`Office Dog`). Omit the section for all pets; `pets = []` for none; an unknown `kind` is skipped without affecting other settings. Keep it last (it's a table section). |

## Layout positions

`[[layout.positions]]` moves an item that the procedural layout already placed.
It does not create furniture, change its kind, or move rooms, walls, or desks.
The setting applies to the terminal after restart. The illustrated desktop uses
fixed rooms; custom-pack windows and the web view also ignore these overrides.

```toml
[[layout.positions]]
floor = 0
item = "lounge.floor-lamp"
x = 118
y = 34
```

`floor` is zero-based. `x` is a terminal column in the scene canvas. `y` is a
half-block pixel row, so the scene has two y pixels per terminal row. The status
footer is outside this coordinate space.

Available item names:

- Lounge: `lounge.couch`, `lounge.floor-lamp`, `lounge.side-table`
- Pantry: `pantry.counter`, `pantry.island`, `pantry.snack-shelf`
- Aisle: `aisle.vending-machine`, `aisle.printer`
- Meeting rooms: `meeting.<room>.north-sofa`, `meeting.<room>.table`,
  `meeting.<room>.south-sofa`
- Plants: `plant.cubicle-west`, `plant.cubicle-east`,
  `plant.meeting-0-north`, `plant.meeting-0-south`
- Wall decor: `wall.bookshelf`, `wall.exit-sign`, `wall.whiteboard`,
  `wall.meeting-screen`
- Procedural pod decor: `pod-decor.<index>`

An item must exist on the selected floor variant. Coupled interaction points
move with their furniture, including couch seats, meeting seats, kitchen-island
stands, and interactive pod decor. Pixtuoid validates the complete override set
for the floor against scene bounds, room bounds, fixed walls and desks, other
furniture, walkable connectivity, and furniture approach routes. If any entry is
invalid, the entire floor falls back to its procedural positions and logs the
reason. No partial override set is rendered.

## System-managed (don't edit — pixtuoid writes these for you)

| Key | Purpose |
|-----|---------|
| `last-seen-version` | Tracks the last version whose "what's new" popup you've seen, so the popup only fires once per upgrade. Pixtuoid rewrites it when the popup fires, on first launch, or to repair an unparseable value — not on every launch. |
| `[sources]` | Per-CLI connection state (`source-id = true/false`), written by the terminal Sources panel (`s`) or `pocket-office connect` / `disconnect` / `sources set` / `setup --yes`. A missing entry means disconnected. Only connected sources supply live coworkers; a first-run terminal office offers setup. |
| `[floating]` | Geometry of the regular desktop window (`width`/`height`/`x`/`y`), saved on close. Sizes below 240×160 clamp up on load; `x`/`y` are dropped when the OS can't report the position (the next launch is OS-placed). A user-set `opacity` is accepted (clamped 0.2–1.0) and preserved across the rewrite, but isn't applied yet. |

## Themes

`pocket-office` and `pocket-office floating` open the same illustrated,
multi-session 200West office. The regular illustrated office starts fullscreen
without a keypress. On macOS it fills the current desktop and appears in the
app switcher (**⌘Tab**);
**F** or **F11** toggles fullscreen in the room, and **Esc** leaves fullscreen.
Fullscreen does not overwrite your saved windowed size. Resizing the window scales the room without
adding or removing desks. Use **↑/↓** or the on-screen elevator to change floors,
from trading through the ordinary office to Vivian’s executive gallery. **←/→**
only changes rooms on the same floor. If more than seven coworkers are idle on one page, the extras appear on
another page; active and waiting sessions aren't subject to that limit.

With the default pets enabled, the trading and regular floors have a corgi;
Vivian’s executive room has a gray cat. The corgi usually sits wagging or
smiling between walks, sometimes sniffs around, and very occasionally rolls
onto its back. An idle coworker passing within reach may stop to pet it.
These use your existing dog and cat names. Disabling a species hides it on
its assigned floors.

Ambient conversations appear above coworkers who meet. Each illustrated
speech bubble gets eight seconds from when it appears, unless work or a
departure interrupts the conversation. In 200West, idle
neighbors also trade short remarks across their desks; someone working or
waiting for approval won't join in. These lines are written for the office,
not taken from your chats. **Tab** opens the live
agent tree. **s** opens Skills and **Shift+S** opens Chats in the local dashboard.
**Esc** backs out of a panel. Chat history and ambient dialogue are
separate: opening the browser does not make the coworkers speak.

From the illustrated office, press **O** or click **O popup** in the bottom bar
to open Vivian’s compact companion. Press **O** to return to the same office.
The popup reads the same live session updates as the full office, across all floors.
It names working agents and raises Vivian’s hand when someone needs your input.
The pin and personal focus timer survive switching views; neither controls Vivian’s pose.
Press **A** for details and respond in the agent’s own session; the popup cannot
grant approvals. The optional Codex approval observer
is never installed by switching views. To opt in, run
`pocket-office popup connect-codex`; to remove it, run
`pocket-office popup disconnect-codex`. These commands manage the observer;
they don't open a window. If Codex asks you to review a new or updated hook,
use `/hooks` in Codex.

On first launch, the window shows how to connect your coding tools. Close the
window, run `pocket-office run` in a terminal and choose the sources to connect.
Quit the terminal office before reopening the desktop office: both use the
same local hook socket. Opening the office by itself doesn't connect a source.

### Org chart

Click **Org chart** or press **G** in the office or companion. Select a card for
its scope, workflows and live helpers. **Esc** backs up one level; closing the
chart returns to the window that opened it. The existing **Tab** agent tree is unchanged.

The chart reads `org-chart.toml` beside the active `config.toml` each time it
opens. Without a profile it can still show live sessions, without assigning
them to anyone. A minimal private profile looks like this:

```toml
[lead]
name = "Team lead"
role = "Sets objectives"

[partner]
name = "Partner"
role = "Works alongside the lead"

[[specialists]]
name = "Planner"
role = "Planning specialist"
scope = "Forecasts and scenario analysis"
workflows = ["Refresh a forecast", "Compare scenarios"]
```

Select a member, choose **Link a session**, then pick the live session that
belongs to them. This saves its exact source/session identity locally; it
does not assign work or change an agent's instructions. Its helpers appear
automatically as the source reports them. Unlinked sessions aren't guessed
from names or project content. Optional `office_alias` matches a unique live
root already explicitly named by a source-prefixed entry in `[agent-names]`.
Choose an alias outside the recurring roster. Project paths are not session
IDs for linking. A Codex conversation requires a verified open root rollout
to be offered in the picker; if the system cannot identify it, it stays
visible but cannot be selected there.
To remove a saved link, remove its entry from that person's `sessions` list
and reopen the chart. Keep the file private: it can contain session identifiers.

If you already maintain a Markdown directory, **replace** the inline profile
with `team_file = "/absolute/path/to/team.md"`. Use a regular Markdown file,
not a symlink. Both the profile and the Markdown file must fit in 128 KiB
each. Mark one lead, one partner and any specialists with unique, stable
IDs using letters, numbers, underscores or hyphens. For example:

```markdown
## Coordinator
<!-- office: lead coordinator -->
**Role:** Direction
**Scope:** Priorities

## Editor
<!-- office: partner editor -->
**Role:** Review
**Scope:** Feedback

## Producer
<!-- office: specialist producer guest:2 -->
**Role:** Production
**Scope:** Scheduling
```

The last token is an optional portrait key. The chart refreshes while open.
Linking a session updates only `[links.<id>]` in the local TOML, never the
Markdown. Don't commit either file. If a record is temporarily unreadable,
the chart marks the last good view as stale. When permanently removing a
member, also remove their local links; dangling links block a profile reload.

### Second Brain field guide

Press **B** or click **2nd brain** in the illustrated office or companion.
Left/right changes sections, up/down scrolls, and **B** returns to the
original window. The page opens its local sources again on each visit and
checks for changes every few seconds while open. It never executes a hook.

List the local sources you want in `second-brain.toml` beside your active
`config.toml`. Use absolute paths, or paths relative to the manifest:

```toml
[[section]]
title = "Starting a session"
kind = "markdown"
file = "operating-guide.md"
heading = "Startup"
```

Omit `heading` to read the document without selecting a section. A section
can also have an optional `intro`. For a dated startup comparison,
`kind = "startup_metrics"` reads `before.characters` and `after.characters`
from a saved JSON measurement. Use `kind = "recent_changes"` for a local
tab-separated change log with named `date`, `area` and `change` columns.
Keep the manifest outside the repository if it points to private notes.

### Local dialogue experiment

The standalone Mac experiment in `experiments/local-office` is not loaded
by Pocket Office. With a recent Swift toolchain and an SDK supporting
Foundation Models, build it separately from that directory:

```sh
swiftc -parse-as-library Office.swift Run.swift -o "$HOME/local-office"
"$HOME/local-office" --check "/absolute/path/to/private/profile"
```

Use a folder outside Git. Supply `cast.json` with a `people` map of two to
four fictional speakers (traits and sample quotes), and a `bonds` map with
one `speaker:listener` entry in each direction for every pair. See
`Checks.swift` for a synthetic example. Use unique keys: the Swift JSON
decoder may silently ignore a repeated key. Optional `memories.json` holds
previous exchanges. The check validates these files without calling a model.
Use `--run` instead of `--check` to try a roughly 30-minute simulation on a
Mac with the on-device model available. Review any new candidate file
before replacing memories. There is no remote fallback.

### Terminal and studio

`pocket-office run` (or `pocket-office tui`) opens the terminal office.
`pocket-office run --theme waterfront` changes only its palette. To open the
separate one-desk studio, use `pocket-office waterfront` or
`pocket-office floating --theme waterfront`. None writes a theme preference.

Waterfront Studio is an explicit, read-only view of Codex, independent of the
regular office's connected sources and hook socket. Use `--session THREAD_ID`
on the `waterfront` subcommand to bind its desk to a specific root chat.
Otherwise it uses `CODEX_THREAD_ID` if available, then looks for an unambiguous
root. On systems that cannot inspect Codex's open files (including Windows),
pass `--session THREAD_ID`, then start a new turn in that chat after opening
Waterfront. An unavailable or ambiguous session leaves the desk empty instead of
borrowing activity from another chat. `pocket-office waterfront --status` prints
changes without opening a window; Ctrl-C stops it. The window closes normally
and never changes your regular floating window's size or position.

## Custom sprite packs

The sprite loader also looks for `sprites/pack.toml` in your Pocket Office
config directory. If that manifest is absent it checks the old
`pixtuoid/sprites/` directory. This automatic lookup does not switch the
desktop out of illustrated mode; an explicit or saved `pack-dir` does.

Create your own character sprites:

```bash
pocket-office init-pack ./my-pack     # extract skeleton template
# edit the .sprite files in ./my-pack
pocket-office validate-pack ./my-pack # check for missing animations
pocket-office run --pack-dir ./my-pack
```

Use `pocket-office floating --pack-dir ./my-pack` to see the pack in a window.
The window then uses the older pixel-art renderer, which fits the number of
desks to its size. If you saved `pack-dir` in the config, remove that setting
and relaunch to return to the illustrated office.

A **robot** pack ships as an example at `crates/pixtuoid/sprites/robot/`. See the
[binary guide](../crates/pixtuoid/CLAUDE.md) for pack loading, and the
[scene engine guide](../crates/pixtuoid-scene/CLAUDE.md) for the recolor palette keys.

## Logging & troubleshooting

The TUI owns your terminal (alternate screen), so runtime diagnostics go to a
**log file** instead of stderr:

| | |
|-----|-----|
| Default path | `~/.cache/pixtuoid/log` (or `$XDG_STATE_HOME/pixtuoid/log` if set) |
| Custom path | set `$PIXTUOID_LOG=/path/to/file` |
| Level | `warn` and above by default; `--log-level debug` or `trace` (or `$RUST_LOG`) raises it |
| Rotation | one generation: past 5 MB the file rotates to `<name>.old` at startup |

Warnings about a misconfigured `config.toml` (bad `[[pets]]`
kind, malformed TOML) are also printed to stderr **before** the office takes
over the screen — scroll back after quitting to see them. If a data source
dies mid-run (e.g. the hook listener), the footer shows a persistent ⚠ warning
and the full error is in the log file.

Crashes are reported separately to `~/.cache/pixtuoid/crash.log`.

Non-TUI commands (`--headless`, `validate-pack`, …) log to stderr directly.

### Truecolor preflight

The pixel-art office renders in 24-bit color. On launch, `pixtuoid run`
**asks your terminal** whether it supports truecolor — it sets an unlikely
24-bit color and queries it back (a `DECRQSS` probe) — rather than guessing from
the terminal's name. If the terminal doesn't confirm, it prints a one-line
stderr warning. It's **warn-only** (never blocks) and scrolls away once the
office takes over. (`$COLORTERM=truecolor` is taken as a yes and skips the query;
the query runs only otherwise.) Run `pixtuoid doctor` for the detected
`terminal:` verdict.

A terminal that's genuinely truecolor but doesn't answer the query (rare) may
still get warned. If you know your terminal is fine, silence the warning with
`$PIXTUOID_NO_TRUECOLOR_WARN=1` (any of `1`/`true`/`yes`/`on`). Note: `tmux`
doesn't implement the `DECRQSS` query, so a truecolor tmux session can trip this
warning — set `$PIXTUOID_NO_TRUECOLOR_WARN=1` (tmux usually advertises
`$COLORTERM`, which skips the query, so most setups never see it).

### When color is disabled (`$NO_COLOR`, `$TERM=dumb`)

The office has **no legible monochrome mode** — it's color end to end. So rather
than render unreadable blocks, `pixtuoid run` refuses to launch the canvas and
explains why when color is turned off:

- **`$NO_COLOR`** (the [no-color.org](https://no-color.org) convention; any
  non-empty value): color output is disabled, so the office can't render. Unset
  `NO_COLOR`, or override per the standard precedence with **`$CLICOLOR_FORCE=1`**
  (forces color on despite `$NO_COLOR`; a `0` value does not force). An *empty*
  `$NO_COLOR` is ignored (it doesn't actually disable color).
- **`$TERM=dumb`**: the terminal can't render escape sequences or color at all.

In both cases use a graphical terminal, or `pixtuoid run --headless` for a plain
text summary (which works fine without color). `pixtuoid doctor` reports the
active color status. This gate applies only to the terminal `run` TUI —
`--headless`, `doctor`, `sources`, and the `floating` window are unaffected.
