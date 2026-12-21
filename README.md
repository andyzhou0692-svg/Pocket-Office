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
cargo build --locked --release -p pixtuoid -p pixtuoid-hook
sh crates/pixtuoid/scripts/install-built.sh target/release "$HOME/.local/bin"
export PATH="$HOME/.local/bin:$PATH"
```
<!-- install:end -->

If a new terminal doesn’t recognize `pocket-office`, add the `export PATH` line above to your shell profile (on a Mac using zsh, `~/.zshrc`). The installer doesn’t change your shell or app settings.

If you’re upgrading, quit the old office before relaunching. The installer places the same hook helper under both names (`pocket-office-hook` and `pixtuoid-hook`) so existing connections can keep calling it. It doesn’t register hooks.

Launch it:

```bash
pocket-office
```

This opens the illustrated office fullscreen on the trading floor. On a Mac, switch away and back with **⌘Tab** like any other app. **↑/↓** ride the elevator, **Tab** opens the live agent tree, **s** opens Skills, and **Shift+S** opens Chats. **Esc** backs out of a panel.

Press **O** in the illustrated office, or click **O popup**, to open Vivian’s always-on-top window. It names the people working across all floors. Vivian raises her hand if anyone is waiting for you; she sleeps when the connected office is idle. **A** shows who’s waiting and any reported approvals. **P** edits your pin, and **F** controls a personal focus timer. The timer doesn’t change anyone’s work status. Press **O** to return to the office, or Enter to save if you’re typing a pin.

Click **Org chart** or press **G** in either window to see your team with office portraits. A small robot marks an actual spawned helper. Select a person to see their scope, workflows and live session tree; closing the chart returns you to the window you opened it from. Your standing team is an optional [local profile](docs/CONFIGURATION.md#org-chart).

Press **B** in the office or companion for the [Second Brain field guide](docs/CONFIGURATION.md#second-brain-field-guide). It reads the setup notes you choose and picks up edits while open.

The office follows Codex turns across individual tool calls. A waiting session still takes priority. Idle coworkers can chat or stop for pizza; ordinary office life uses no AI calls. The [optional on-device dialogue experiment](docs/CONFIGURATION.md#local-dialogue-experiment) is a separate Mac program.

On your first launch, close the graphical window before opening `pocket-office run`. Press `s` to connect the agent tools you use, quit with `q`, then reopen `pocket-office`. The terminal and graphical offices use the same local connection, so run one at a time. Your existing connections and names carry over. `pocket-office floating` also opens the graphical office.

For the **Waterfront Studio** floating theme, run `pocket-office waterfront`.
Vivian types during a real Codex turn, relaxes between turns, and raises her hand
when the session is waiting. Click her desk for a close-up; click again to return.
In a terminal outside Codex, `pocket-office waterfront --session THREAD_ID` follows
one specific chat. Add `--status` to see the same state changes as text.
This view reads local Codex activity; it makes no model calls, installs no hooks,
and can run alongside your regular office.

### Local skill dashboard

From a source checkout, run `python3 scripts/skill-monitor/server.py --open` (Python 3.11 or later). Open **Activity** and select a conversation to read excerpts from its two most recent completed exchanges. Messages are read on demand from local Codex or Claude records. The dashboard listens on `127.0.0.1`.

In the terminal office, press **Shift+S** to open the same monitor, then **Tab** to **Chats** and **Enter** to read a conversation. **Esc** returns to the previous view. The [macOS dashboard shortcut](scripts/skill-monitor/Open%20Pocket%20Office%20Dashboard.command) starts the local service and opens the terminal view. It uses a prebuilt office and does not install or compile anything. If needed, set `POCKET_OFFICE_PYTHON` to the absolute path of an existing Python 3.11+ interpreter and `POCKET_OFFICE_BIN` to an existing office executable. Set `POCKET_OFFICE_SKILL_PROJECT` to choose the workspace to inspect.

## Features

<!-- features:start · generated from site/src/features.json by `just gen-readme` — edit the JSON, not this table -->
| | Feature | Description |
|---|---|---|
| 🏢 | **Multi-agent office** | Each agent session gets a desk; overflow agents auto-fill new floors |
| 🛗 | **Multi-floor office** | PageUp/PageDown/↑↓/jk to navigate floors with slide transition |
| 🪟 | **Floating desktop window** | `pocket-office` opens the illustrated office; ride the elevator from trading to Vivian’s executive room with ↑/↓ |
| 🎛️ | **Vibing** | 200West stays on screen while a sun and moon arc the Hudson skyline and weather rolls past the windows (rain, storm, snow, fog, overcast, windy, smog) |
| 🐾 | **Office pets** | A corgi explores the illustrated office and sometimes stops for a passing coworker to pet it. Vivian shares her floor with a gray cat. In the terminal office, click a pet for pixel-art hearts |
| 🗂️ | **Agent tree dashboard** | Tab opens a foldable tree of every floor's agents — badged by CLI, with activity tints and tool-call counts |
| 🧭 | **Office spaces** | Cubicles, a meeting lounge, and a pantry — the office is laid out in distinct furnished zones, not just a grid of identical desks |
| <img src="docs/images/pix-icons/walk.png" alt=""> | **Animated characters** | Typing, waiting (`?`), sleeping (z's), walking with A\*-routed pathfinding |
| <img src="docs/images/pix-icons/palette.png" alt=""> | **Team palette** | Shirt + pants colored by working directory (same repo → same color, a glanceable org-chart); hair/skin per agent. 16 curated outfits |
| <img src="docs/images/pix-icons/glow.png" alt=""> | **Per-tool monitor glow** | Edit = blue, Bash = orange, Read = cyan — scannable at a glance |
| <img src="docs/images/pix-icons/magnify.png" alt=""> | **Hover tooltips** | In the terminal office, hover over a coworker for session duration, tool calls and active time, or over furniture for its name |
| <img src="docs/images/pix-icons/shield.png" alt=""> | **Hook-safe** | The shim always exits 0 — a stuck visualizer can never block your agent |
<!-- features:end -->

The bottom bar counts live sessions separately from decorative residents. All working or waiting coworkers have a place. If a floor fills up, **←/→** visits its extra rooms without changing floors. Vivian has one workstation in her private gallery, behind the board table.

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

Pocket Office uses `~/.config/pocket-office/config.toml` on a fresh install. If your only settings file is in the older `~/.config/pixtuoid/` folder, the app keeps using it. See [configuration](docs/CONFIGURATION.md) to set desk capacity, names, pets or a custom sprite pack. The default desktop shows the illustrated 200West rooms; `pocket-office run --theme waterfront` changes only the terminal palette for that run.

## How it works

Agent CLIs emit local lifecycle events through a hook shim or read-only transcript watching. Both the desktop and terminal use that same office state and movement logic. The desktop draws the illustrated rooms; the terminal uses half-block sprites.

Pocket Office retains the inherited internal Rust crate and binary names (`pixtuoid*`) for compatibility. The user-facing launch command is `pocket-office`.

## Privacy and security

Pocket Office is local-only and telemetry-free. It does not send session data to a server and does not make model calls. Read [SECURITY.md](SECURITY.md) for the exact trust boundaries and vulnerability reporting process.

## Contributing

Contributions are welcome, especially sprite and decoration polish and agent CLI adapters. Read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) before opening a pull request.

## License

Pocket Office is available under the [MIT License](LICENSE).

## Origins

Pocket Office began as a fork of [Pixtuoid](https://github.com/IvanWng97/pixtuoid) and is independently developed and maintained by Andy Zhou.
