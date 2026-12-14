<p align="center">
  <img src="docs/images/sprite-banner.png" alt="Pocket Office characters" width="500" />
</p>

<h1 align="center">Pocket Office</h1>

<p align="center">
  <em>Your real AI sessions, at work in an illustrated waterfront office.</em>
</p>

<p align="center">
  <a href="https://github.com/andyzhou0692-svg/Pocket-Office/stargazers"><img src="https://img.shields.io/github/stars/andyzhou0692-svg/Pocket-Office?style=flat-square" alt="Stars" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square" alt="License" /></a>
  <a href="https://github.com/andyzhou0692-svg/Pocket-Office/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/andyzhou0692-svg/Pocket-Office/ci.yml?style=flat-square&label=CI" alt="CI" /></a>
</p>

<p align="center">
  <img src="docs/illustrated-office.png" alt="Pocket Office: coworkers in the illustrated trading room" width="800" />
</p>

## What it is

Pocket Office turns real Claude Code and Codex sessions into coworkers in a small pixel office. Working agents type at their desks, waiting agents ask for attention, idle coworkers wander, chat and visit shared spaces.

It is a local ambient display, not another agent system. The office does not classify your work, call a model or spend tokens to decide what a character should do.

## Quick start

Build the current release from source:

<!-- install:start · generated from site/src/install.json by `just gen-readme` — edit the JSON, not this block -->
**From source** (macOS or Linux):

```bash
git clone https://github.com/andyzhou0692-svg/Pocket-Office.git
cd Pocket-Office
cargo build --release -p pixtuoid
mkdir -p "$HOME/.local/bin"
install -m 755 target/release/pixtuoid "$HOME/.local/bin/pocket-office"
```
<!-- install:end -->

Launch it:

```bash
pocket-office
```

This opens the full illustrated office. Click **Next** or **Prev**, or use the left/right arrow keys, to visit trading, the office floors, and Vivian’s office. Active coworkers type; waiting coworkers raise a hand. The bottom bar distinguishes live sessions from decorative residents. No space bar or theme flag is needed.

For first-time setup, open `pocket-office run`, press `s` to connect the agent tools you use, then quit with `q` before starting the graphical office. Your existing connections and names carry over. `pocket-office floating` opens the same graphical window. The terminal office and its agent dashboard remain available with `pocket-office run`.

For the **Waterfront Studio** floating theme, run `pocket-office waterfront`.
Vivian types during a real Codex turn, relaxes between turns, and raises her hand
when the session is waiting. Click her desk for a close-up; click again to return.
In a terminal outside Codex, `pocket-office waterfront --session THREAD_ID` follows
one specific chat. Add `--status` to see the same state changes as text.
This view reads local Codex activity; it makes no model calls, installs no hooks,
and can run alongside your regular office.

### Local skill dashboard

From a source checkout, run `python3 scripts/skill-monitor/server.py --open` (Python 3.11 or later). Open **Activity** and select a conversation to read excerpts from its two most recent completed exchanges. Messages are read on demand from local Codex or Claude records. The dashboard listens on `127.0.0.1`.

In the terminal office, press **Shift+S** to open the same monitor, then **Tab** to **Chats** and **Enter** to read a conversation. **Esc** returns to the previous view. The macOS launcher starts both the local service and the terminal view. [Open Pocket Office Dashboard](scripts/skill-monitor/Open%20Pocket%20Office%20Dashboard.command). Set `POCKET_OFFICE_SKILL_PROJECT` to the workspace whose skills and hooks you want to inspect.

## Features

<!-- features:start · generated from site/src/features.json by `just gen-readme` — edit the JSON, not this table -->
| | Feature | Description |
|---|---|---|
| 🏢 | **Multi-agent office** | Each agent session gets a desk; overflow agents auto-fill new floors |
| 🛗 | **Multi-floor office** | PageUp/PageDown/↑↓/jk to navigate floors with slide transition |
| 🪟 | **Floating desktop window** | `pocket-office` opens the illustrated, always-on-top office; use the floor arrows to visit coworkers |
| 🎛️ | **Vibing** | 200West stays on screen while a sun and moon arc the Hudson skyline and weather rolls past the windows (rain, storm, snow, fog, overcast, windy, smog) |
| 🐾 | **Office pets** | A cat or dog (one per floor) roams desks, pantry, sofas; sleeps near idle agents. Click to pet — pixel-art hearts float up |
| 🗂️ | **Agent tree dashboard** | Tab opens a foldable tree of every floor's agents — badged by CLI, with activity tints and tool-call counts |
| 🧭 | **Office spaces** | Cubicles, a meeting lounge, and a pantry — the office is laid out in distinct furnished zones, not just a grid of identical desks |
| <img src="docs/images/pix-icons/walk.png" alt=""> | **Animated characters** | Typing, waiting (`?`), sleeping (z's), walking with A\*-routed pathfinding |
| <img src="docs/images/pix-icons/palette.png" alt=""> | **Team palette** | Shirt + pants colored by working directory (same repo → same color, a glanceable org-chart); hair/skin per agent. 16 curated outfits |
| <img src="docs/images/pix-icons/glow.png" alt=""> | **Per-tool monitor glow** | Edit = blue, Bash = orange, Read = cyan — scannable at a glance |
| <img src="docs/images/pix-icons/magnify.png" alt=""> | **Hover tooltips** | Hover an agent for session duration, tool-call count and active-time %; hover any furniture — desks, sofas, plants, vending machine, printer — for its name |
| <img src="docs/images/pix-icons/shield.png" alt=""> | **Hook-safe** | The shim always exits 0 — a stuck visualizer can never block your agent |
<!-- features:end -->

Pocket Office adds five persistent residents, three additional quiet-period coworkers, higher-detail character faces and richer office assets. Vivian represents the real root session. Real subagents can appear as Tom, Jess, Amy or Alison through local zero-token keyword preferences, with recurring roster names for overflow. The office shows every active or waiting agent and uses idle coworkers only to reach a minimum population of eight. Completed working avatars walk out before quiet coworkers take their seats. The default `200West` office includes Hudson traffic, occasional yachts and a suited paddleboard commuter.

## Supported tools

<!-- tools:start · generated from site/src/sources.json by `just gen-readme` — edit the JSON, not this table -->
| Tool | Runs on |
|---|---|
| [Claude Code](https://code.claude.com) | macOS · Linux · Windows\* |
| [Codex CLI](https://github.com/openai/codex) | macOS · Linux · Windows\* |

_Also supported: [Antigravity CLI](https://github.com/antiGravity-AI/antigravity-cli), [DeepSeek-Reasonix](https://github.com/esengine/DeepSeek-Reasonix), [CodeWhale](https://github.com/Hmbown/CodeWhale), [Copilot CLI](https://github.com/github/copilot-cli), [opencode](https://github.com/anomalyco/opencode), [Cursor CLI](https://cursor.com/cli), [Hermes Agent](https://hermes-agent.nousresearch.com), [Oh My Pi](https://omp.sh), [OpenClaw](https://github.com/openclaw/openclaw)._

**→ [Supported tools and setup notes](https://github.com/andyzhou0692-svg/Pocket-Office#supported-tools)**

_\* experimental — limited testing, unsigned binaries._
<!-- tools:end -->

## Configuration

Configuration currently lives at `~/.config/pixtuoid/config.toml`. This inherited path remains stable so existing users and hook integrations do not break. Every key is optional. See [docs/CONFIGURATION.md](docs/CONFIGURATION.md) for desk capacity, persistent visual names, pets, custom sprite packs and furniture positions. The regular office still defaults to `200West`; `pocket-office run --theme waterfront` selects the Waterfront **palette** for one terminal run. The illustrated room is in the floating view.

## How it works

Agent CLIs emit local lifecycle events through a hook shim or read-only transcript watching. A reducer turns those events into office state and the shared renderer paints the terminal, floating window and web surfaces.

Pocket Office retains the inherited internal Rust crate and binary names (`pixtuoid*`) for compatibility. The user-facing launch command is `pocket-office`.

## Privacy and security

Pocket Office is local-only and telemetry-free. It does not send session data to a server and does not make model calls. Read [SECURITY.md](SECURITY.md) for the exact trust boundaries and vulnerability reporting process.

## Contributing

Contributions are welcome, especially sprite and decoration polish and agent CLI adapters. Read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) before opening a pull request.

## License

Pocket Office is available under the [MIT License](LICENSE).

## Origins

Pocket Office began as a fork of [Pixtuoid](https://github.com/IvanWng97/pixtuoid) and is independently developed and maintained by Andy Zhou.
