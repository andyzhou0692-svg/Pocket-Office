use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "pixtuoid",
    version,
    about = "A live illustrated office for your AI coding agents"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Option<Cmd>,

    /// Log verbosity. The TUI always logs warn+ to a file
    /// (~/.cache/pixtuoid/log, or $PIXTUOID_LOG /
    /// $XDG_STATE_HOME/pixtuoid/log); debug/trace raise the file's
    /// verbosity. Non-TUI commands log to stderr at this level.
    /// ($RUST_LOG remains the escape hatch for full directive syntax.)
    #[arg(long, global = true, value_enum, default_value = "info")]
    pub log_level: LogLevel,
}

/// The source-input flags shared VERBATIM by `run` and `floating` (the two
/// commands that wire sources → reducer → renderer). Flattened in via
/// `#[command(flatten)]` so the four flags can't drift between the two commands.
#[derive(Debug, Default, clap::Args)]
pub struct SourceArgs {
    /// 200West: regular office. Waterfront: terminal palette in run; single-chat Codex studio in floating.
    #[arg(long, value_enum)]
    pub theme: Option<PublicTheme>,
    /// Empty/whitespace is rejected: an explicit override deserves a loud
    /// answer, and bind("") would strand a relative `.lock` in the CWD.
    #[arg(long, value_parser = parse_nonempty_path, value_hint = clap::ValueHint::FilePath)]
    pub socket: Option<PathBuf>,
    #[arg(long, value_hint = clap::ValueHint::DirPath)]
    pub projects_root: Option<PathBuf>,
    /// Override the Codex sessions root (default ~/.codex/sessions).
    /// Point at a temp dir to replay fixtures into a headless run.
    #[arg(long, value_hint = clap::ValueHint::DirPath)]
    pub codex_sessions_root: Option<PathBuf>,
    #[arg(long, value_hint = clap::ValueHint::DirPath)]
    pub pack_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum PublicTheme {
    #[value(name = "200West")]
    TwoHundredWest,
    Waterfront,
}

fn parse_thread_id(s: &str) -> Result<String, String> {
    pixtuoid_core::source::codex::is_session_uuid(s)
        .then(|| s.to_ascii_lowercase())
        .ok_or_else(|| "expected a Codex thread UUID".to_owned())
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Open the terminal office.
    #[command(visible_alias = "tui")]
    Run {
        #[command(flatten)]
        source: SourceArgs,
        /// Cap desks per floor, ≥ 1 (auto-computed from terminal size if
        /// unset). 0 is rejected: it would permanently zero every floor's
        /// capacity and silently drop every agent (the boot atomics only
        /// grow via fetch_max, gated on capacity > 0).
        #[arg(long, hide = true, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..))]
        max_desks: Option<usize>,
        /// Skip the TUI entirely — useful for CI / scripting.
        /// Prints a one-line `agents=[label@desk:state, ...]` summary every
        /// 200ms when it changes.
        #[arg(long, default_value_t = false)]
        headless: bool,
    },
    /// Open the illustrated multi-floor office (the default); --theme waterfront opens the single-chat studio.
    Floating {
        #[command(flatten)]
        source: SourceArgs,
        /// Preview the original illustrated room with the regular office feed. Use a separate hook socket.
        #[arg(long, requires = "socket", conflicts_with_all = ["theme", "pack_dir"])]
        original_art_preview: bool,
        /// Bind the preview's sole illustrated workstation to this real Codex root chat.
        #[arg(long, requires = "original_art_preview", value_name = "THREAD_ID", value_parser = parse_thread_id)]
        session: Option<String>,
    },
    /// Open Waterfront Studio, following a real Codex session without taking the office hook socket.
    Waterfront {
        /// Follow this exact root chat. Otherwise uses CODEX_THREAD_ID or an unambiguous open chat where supported.
        #[arg(long, value_name = "THREAD_ID", value_parser = parse_thread_id)]
        session: Option<String>,
        /// Override the Codex sessions directory.
        #[arg(long, value_hint = clap::ValueHint::DirPath)]
        codex_sessions_root: Option<PathBuf>,
        /// Print live state changes instead of opening a window. Ctrl-C to stop.
        #[arg(long)]
        status: bool,
    },
    /// Save Vivian's portrait or manage approval notifications. To open her popup, press O in the illustrated office.
    Popup {
        // The Mac helper accepted a redundant --popup on snapshots in either position.
        #[arg(long = "popup", hide = true, global = true)]
        companion_mode: bool,
        #[command(subcommand)]
        action: PopupAction,
    },
    /// Validate a custom sprite pack directory.
    ValidatePack {
        /// Path to the pack directory (must contain pack.toml).
        #[arg(value_hint = clap::ValueHint::DirPath)]
        pack_dir: PathBuf,
    },
    /// Extract a skeleton sprite pack to a directory for customization.
    InitPack {
        /// Destination directory (created if absent).
        #[arg(value_hint = clap::ValueHint::DirPath)]
        dest: PathBuf,
        /// Overwrite existing files.
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Diagnose source health: connection, hooks, and decode drift recorded in
    /// the log. Read-only.
    Doctor,
    /// List agent sources + their connection state, or apply a set. The
    /// scriptable twin of the in-TUI Sources panel (Raycast / automation).
    Sources {
        #[command(subcommand)]
        action: Option<SourcesAction>,
        /// Emit machine-readable JSON instead of a table. `global` so it's
        /// honored both before and after `set` (`sources --json set …` ==
        /// `sources set … --json`) — the natural Raycast/script form.
        #[arg(long, global = true)]
        json: bool,
    },
    /// Connect one or more sources: install their hooks + persist the choice.
    /// A running office reflects it on its next launch.
    Connect {
        /// Source ids, e.g. `claude-code codex`.
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Disconnect one or more sources: remove their hooks + persist the choice.
    Disconnect {
        /// Source ids, e.g. `codex cursor`.
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// First-run setup: detect installed agent CLIs and connect them — the headless
    /// twin of the in-TUI onboarding (for Raycast / CI / scripting). Without
    /// `--yes` it's a DRY RUN that only prints what it would connect (writing to
    /// another tool's config is opt-in).
    Setup {
        /// Apply: actually connect the detected CLIs (install their hooks). Without
        /// it, `setup` only previews the detected set.
        #[arg(long)]
        yes: bool,
    },
    /// Print a shell completion script to stdout, e.g.
    /// `pixtuoid completions zsh > ~/.zfunc/_pixtuoid`. Package managers install
    /// these automatically; this command lets `cargo install` / `npm` users do it
    /// themselves for any shell.
    Completions {
        /// Target shell.
        shell: clap_complete::Shell,
    },
    /// Print the roff man page to stdout (`pixtuoid man > pixtuoid.1`). A
    /// packaging interface — generated from the same clap definitions as `--help`.
    #[command(hide = true)]
    Man,
}

#[derive(Debug, Subcommand)]
pub enum PopupAction {
    /// Save the companion as a PNG without opening a window or reading session data.
    #[command(long_flag = "snapshot")]
    Snapshot {
        #[arg(value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
        file: PathBuf,
    },
    // Existing Codex observer registrations pass this exact flag.
    #[command(hide = true, long_flag = "codex-event")]
    CodexEvent,
    /// Opt in to the separate, read-only Codex approval observer.
    ConnectCodex,
    /// Remove only the popup's opt-in Codex observer.
    DisconnectCodex,
}

#[derive(Debug, Subcommand)]
pub enum SourcesAction {
    /// Make the connected set EXACTLY these ids (declarative — everything else
    /// disconnects). Backs the Raycast multi-select checkbox-form. `--json` is
    /// the global flag on `sources` (works before or after `set`).
    Set {
        #[arg(required = true)]
        ids: Vec<String>,
    },
}

/// `--log-level` values. A typed enum (not a free `String`) so a typo like
/// `dbug` is a hard clap parse error instead of silently parsing as an
/// `EnvFilter` TARGET directive (`dbug=trace`) that filters everything off —
/// the #157 silent-diagnostics class. `$RUST_LOG` stays the escape hatch for
/// full tracing directive syntax (targets, per-module levels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    /// The tracing level token — exactly the strings the old free-form
    /// `--log-level` accepted, so every `EnvFilter` built from it is
    /// unchanged; the enum only moved typo rejection to the clap seam.
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }
}

impl Cli {
    pub fn cmd_or_default(self) -> (LogLevel, Cmd) {
        let level = self.log_level;
        let cmd = self.cmd.unwrap_or(Cmd::Floating {
            source: SourceArgs {
                theme: None,
                socket: None,
                projects_root: None,
                codex_sessions_root: None,
                pack_dir: None,
            },
            original_art_preview: false,
            session: None,
        });
        (level, cmd)
    }
}

#[cfg(test)]
mod companion_command_tests {
    use super::*;
    #[test]
    fn popup_requires_an_observer_action_and_never_cold_starts_the_window() {
        let err = Cli::try_parse_from(["pocket-office", "popup"]).unwrap_err();
        assert_ne!(err.exit_code(), 0);
        let (_, default) = Cli::try_parse_from(["pocket-office"])
            .unwrap()
            .cmd_or_default();
        assert!(matches!(default, Cmd::Floating { .. }));
    }

    #[test]
    fn popup_observer_commands_and_installed_hook_still_parse() {
        for action in ["connect-codex", "disconnect-codex", "--codex-event"] {
            Cli::try_parse_from(["pocket-office", "popup", action]).unwrap();
        }
        let help = Cli::try_parse_from(["pocket-office", "popup", "--help"]).unwrap_err();
        assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
        let help = help.to_string();
        assert!(help.contains("connect-codex") && help.contains("disconnect-codex"));
        assert!(!help.contains("--codex-event"));
    }
}

fn parse_nonempty_path(s: &str) -> Result<PathBuf, String> {
    if s.trim().is_empty() {
        Err("must not be empty — pass a path, or drop the flag for the default".into())
    } else {
        Ok(PathBuf::from(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_art_preview_only_runs_with_an_explicit_floating_endpoint() {
        let args = ["pocket-office", "floating", "--original-art-preview"];
        let mut with_endpoint = args.to_vec();
        with_endpoint.extend(["--socket", "preview.sock"]);
        assert!(Cli::try_parse_from(&with_endpoint).is_ok());
        assert!(Cli::try_parse_from(args).is_err());
        assert!(Cli::try_parse_from(["pocket-office", "run", "--original-art-preview"]).is_err());
        with_endpoint.extend(["--session", "01234567-89ab-cdef-0123-456789abcdef"]);
        assert!(Cli::try_parse_from(&with_endpoint).is_ok());
        with_endpoint.extend(["--theme", "waterfront"]);
        assert!(Cli::try_parse_from(&with_endpoint).is_err());
        assert!(Cli::try_parse_from([
            "pocket-office",
            "floating",
            "--session",
            "01234567-89ab-cdef-0123-456789abcdef"
        ])
        .is_err());
    }

    #[test]
    fn waterfront_is_an_explicit_live_choice() {
        assert!(matches!(
            Cli::try_parse_from(["pocket-office"])
                .unwrap()
                .cmd_or_default()
                .1,
            Cmd::Floating {
                original_art_preview: false,
                session: None,
                ..
            }
        ));
        for cmd in ["run", "floating"] {
            assert!(Cli::try_parse_from(["pocket-office", cmd, "--theme", "waterfront"]).is_ok());
            assert!(Cli::try_parse_from(["pocket-office", cmd, "--theme", "typo"]).is_err());
        }
        assert!(Cli::try_parse_from([
            "pocket-office",
            "waterfront",
            "--session",
            "01234567-89ab-cdef-0123-456789abcdef",
            "--status"
        ])
        .is_ok());
        assert!(Cli::try_parse_from([
            "pocket-office",
            "waterfront",
            "--session",
            "../../another-chat"
        ])
        .is_err());
    }

    #[test]
    fn empty_socket_is_a_hard_parse_error() {
        // An explicit override deserves a loud answer: bind("") would die
        // late with an opaque error and strand a relative `.lock` in the CWD.
        for v in ["", "   "] {
            let err = Cli::try_parse_from(["pixtuoid", "run", "--socket", v]).unwrap_err();
            assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
        }
    }

    #[test]
    fn log_level_typo_is_a_hard_parse_error() {
        // A free String silently parsed a typo like `dbug` as an EnvFilter
        // TARGET directive (everything filtered off — the #157 class); the
        // ValueEnum makes it a loud clap error at the seam.
        let err = Cli::try_parse_from(["pixtuoid", "--log-level", "dbug"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::InvalidValue);
    }

    #[test]
    fn max_desks_zero_is_a_hard_parse_error() {
        // 0 would permanently zero every floor's capacity (the per-frame
        // re-seed guards `> 0`, so the atomics never grow) — every agent
        // silently dropped. Rejected at the clap seam.
        let err = Cli::try_parse_from(["pixtuoid", "run", "--max-desks", "0"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::ValueValidation);
    }

    #[test]
    fn log_level_valid_values_map_to_the_same_filter_tokens_as_before() {
        // The enum's as_str must be exactly the strings the old free-form
        // --log-level accepted, and each must build a valid EnvFilter — the
        // typed seam may not change any accepted filter.
        for (raw, lvl) in [
            ("error", LogLevel::Error),
            ("warn", LogLevel::Warn),
            ("info", LogLevel::Info),
            ("debug", LogLevel::Debug),
            ("trace", LogLevel::Trace),
        ] {
            let cli = Cli::try_parse_from(["pixtuoid", "--log-level", raw]).unwrap();
            assert_eq!(cli.log_level, lvl);
            assert_eq!(lvl.as_str(), raw, "filter token must be unchanged");
            assert!(
                tracing_subscriber::EnvFilter::try_new(lvl.as_str()).is_ok(),
                "{raw} must parse as an EnvFilter level"
            );
        }
    }

    #[test]
    fn max_desks_positive_parses() {
        let cli = Cli::try_parse_from(["pixtuoid", "run", "--max-desks", "4"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Run {
                max_desks: Some(4),
                ..
            })
        ));
    }

    #[test]
    fn dormant_themes_stay_unavailable() {
        assert!(Cli::try_parse_from(["pixtuoid", "--theme", "normal"]).is_err());
        assert!(Cli::try_parse_from(["pixtuoid", "run", "--theme", "dracula"]).is_err());
    }

    #[test]
    fn cmd_or_default_opens_the_full_graphical_office() {
        let cli = Cli {
            cmd: None,
            log_level: LogLevel::Info,
        };
        let (level, cmd) = cli.cmd_or_default();
        assert_eq!(level, LogLevel::Info);
        assert!(matches!(
            cmd,
            Cmd::Floating {
                original_art_preview: false,
                session: None,
                ..
            }
        ));
    }

    #[test]
    fn cmd_or_default_preserves_explicit_subcommand() {
        let cli = Cli {
            cmd: Some(Cmd::ValidatePack {
                pack_dir: PathBuf::from("/some/pack"),
            }),
            log_level: LogLevel::Debug,
        };
        let (level, cmd) = cli.cmd_or_default();
        assert_eq!(level, LogLevel::Debug);
        assert!(matches!(cmd, Cmd::ValidatePack { .. }));
    }

    #[test]
    fn floating_subcommand_parses_with_shared_run_flags() {
        let cli =
            Cli::try_parse_from(["pixtuoid", "floating", "--projects-root", "/tmp/p"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Floating {
                source: SourceArgs {
                    projects_root: Some(_),
                    ..
                },
                ..
            })
        ));
    }

    #[test]
    fn floating_subcommand_rejects_empty_socket() {
        // The shared `parse_nonempty_path` guard applies to floating's --socket too.
        assert!(Cli::try_parse_from(["pixtuoid", "floating", "--socket", "  "]).is_err());
    }

    #[test]
    fn sources_list_parses_with_json() {
        let cli = Cli::try_parse_from(["pixtuoid", "sources", "--json"]).unwrap();
        assert!(matches!(
            cli.cmd,
            Some(Cmd::Sources {
                action: None,
                json: true
            })
        ));
    }

    #[test]
    fn sources_set_parses_its_ids() {
        let cli = Cli::try_parse_from(["pixtuoid", "sources", "set", "codex", "cursor"]).unwrap();
        match cli.cmd {
            Some(Cmd::Sources {
                action: Some(SourcesAction::Set { ids }),
                ..
            }) => assert_eq!(ids, vec!["codex".to_string(), "cursor".to_string()]),
            other => panic!("expected sources set, got {other:?}"),
        }
    }

    #[test]
    fn sources_json_is_global_across_the_set_subcommand() {
        // --json must bind the same flag whether it precedes OR follows `set`
        // (the natural Raycast/script form) — the global-arg fix.
        for args in [
            ["pixtuoid", "sources", "--json", "set", "codex"],
            ["pixtuoid", "sources", "set", "codex", "--json"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert!(
                matches!(
                    cli.cmd,
                    Some(Cmd::Sources {
                        action: Some(SourcesAction::Set { .. }),
                        json: true
                    })
                ),
                "args {args:?} must parse json=true"
            );
        }
    }

    #[test]
    fn connect_requires_at_least_one_id() {
        // `required = true` on the ids vec — a bare `connect` is a parse error.
        assert!(Cli::try_parse_from(["pixtuoid", "connect"]).is_err());
    }

    #[test]
    fn connect_and_disconnect_parse_multiple_ids() {
        let c = Cli::try_parse_from(["pixtuoid", "connect", "claude-code", "codex"]).unwrap();
        assert!(matches!(c.cmd, Some(Cmd::Connect { .. })));
        let d = Cli::try_parse_from(["pixtuoid", "disconnect", "codex", "--json"]).unwrap();
        assert!(matches!(d.cmd, Some(Cmd::Disconnect { json: true, .. })));
    }

    #[test]
    fn setup_defaults_to_dry_run_and_takes_yes() {
        let dry = Cli::try_parse_from(["pixtuoid", "setup"]).unwrap();
        assert!(matches!(dry.cmd, Some(Cmd::Setup { yes: false })));
        let apply = Cli::try_parse_from(["pixtuoid", "setup", "--yes"]).unwrap();
        assert!(matches!(apply.cmd, Some(Cmd::Setup { yes: true })));
    }

    #[test]
    fn completions_takes_a_shell_value() {
        let c = Cli::try_parse_from(["pixtuoid", "completions", "zsh"]).unwrap();
        assert!(matches!(
            c.cmd,
            Some(Cmd::Completions {
                shell: clap_complete::Shell::Zsh
            })
        ));
        // A bogus shell is a hard parse error (typed ValueEnum), not a runtime bail.
        assert!(Cli::try_parse_from(["pixtuoid", "completions", "nonsense"]).is_err());
    }

    /// The packaging guard (ripgrep's zsh-coverage check analogue): a clap-derive
    /// change can't silently ship a binary whose generated completions/man are
    /// empty or miss a subcommand. Cheap — generate into a buffer in-process.
    #[test]
    fn completions_and_man_generate_non_empty_and_cover_subcommands() {
        use clap::CommandFactory;

        for shell in [
            clap_complete::Shell::Bash,
            clap_complete::Shell::Zsh,
            clap_complete::Shell::Fish,
        ] {
            let mut buf = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "pixtuoid", &mut buf);
            let script = String::from_utf8(buf).expect("completion script is utf-8");
            assert!(!script.is_empty(), "{shell:?} completion script is empty");
            // A representative subcommand from across the tree must be present, so a
            // dropped/renamed subcommand trips this rather than shipping silently.
            assert!(
                script.contains("floating") && script.contains("doctor"),
                "{shell:?} completion script is missing a known subcommand"
            );
        }

        let mut man = Vec::new();
        clap_mangen::Man::new(Cli::command())
            .render(&mut man)
            .expect("man render");
        let man = String::from_utf8(man).expect("man page is utf-8");
        assert!(man.contains("pixtuoid"), "man page missing program name");
        // Same dropped-subcommand teeth as the completions loop: clap_mangen
        // renders a SUBCOMMANDS section, so a removed/renamed subcommand trips this
        // rather than shipping a man page that silently lost it.
        assert!(
            man.contains("doctor"),
            "man page SUBCOMMANDS section is missing a known subcommand"
        );
    }
}
