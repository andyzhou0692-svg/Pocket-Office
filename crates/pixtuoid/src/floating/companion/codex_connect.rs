//! The observer is independent of Pocket Office's regular hooks. Its exact
//! handler shape and distinctive statusMessage identify it without changing
//! the user's hook policies, trust decisions, or someone else's handler.
use std::path::Path;

use crate::install::{
    codex::default_config_path, io::lock_config, merge::hook_path_str, shell_single_quote,
};
use anyhow::{bail, ensure, Context, Result};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

const EVENTS: [&str; 4] = [
    "PermissionRequest",
    "PostToolUse",
    "Stop",
    "UserPromptSubmit",
];
const MARKER: &str = "Pocket Office: Vivian companion observer";
const TIMEOUT_SECONDS: i64 = 1;
const BACKUP_SUFFIX: &str = "vivian-companion.bak";

pub(super) fn configure(enable: bool, command_path: &Path) -> Result<()> {
    configure_at(&default_config_path()?, enable, command_path)
}

fn configure_at(path: &Path, enable: bool, command_path: &Path) -> Result<()> {
    if !enable && !path.try_exists()? {
        return Ok(());
    }
    let guard = lock_config(path)?;
    let old = guard.read()?;
    if let Some(new) = edit(&old, enable, command_path)? {
        guard.backup_once(BACKUP_SUFFIX)?;
        guard.write_atomic(&new)?;
    }
    Ok(())
}

fn owned_group(command: &str) -> InlineTable {
    let mut handler = InlineTable::new();
    handler.insert("type", "command".into());
    handler.insert("command", command.into());
    handler.insert("timeout", TIMEOUT_SECONDS.into());
    handler.insert("statusMessage", MARKER.into());
    let mut hooks = Array::new();
    hooks.push(Value::InlineTable(handler));
    let mut group = InlineTable::new();
    group.insert("hooks", Value::Array(hooks));
    group
}

struct ObserverCommands {
    current: String,
    retired: String,
}

// Only the first exact current registration survives connect. Disconnect drops
// both known shapes; a look-alike aborts the entire edit before anything is saved.
fn should_prune(
    group: &InlineTable,
    commands: &ObserverCommands,
    enable: bool,
    kept_current: &mut bool,
) -> Result<bool> {
    let handlers = group
        .get("hooks")
        .and_then(Value::as_array)
        .context("unsupported hook group: expected a hooks array; configuration not changed")?;
    for handler in handlers {
        let h = handler
            .as_inline_table()
            .context("unsupported non-table hook handler; configuration not changed")?;
        let marker = h.get("statusMessage").and_then(Value::as_str) == Some(MARKER);
        let cmd = h.get("command").and_then(Value::as_str);
        let current = cmd == Some(commands.current.as_str());
        let matches_command = current || cmd == Some(commands.retired.as_str());
        if marker || matches_command {
            ensure!(
                marker
                    && matches_command
                    && group.len() == 1
                    && handlers.len() == 1
                    && h.len() == 4
                    && h.get("type").and_then(Value::as_str) == Some("command")
                    && h.get("timeout").and_then(Value::as_integer) == Some(TIMEOUT_SECONDS),
                "Vivian hook has a different path or was edited; configuration not changed"
            );
            if enable && current && !*kept_current {
                *kept_current = true;
                return Ok(false);
            }
            return Ok(true);
        }
    }
    Ok(false)
}

fn edit(text: &str, enable: bool, path: &Path) -> Result<Option<String>> {
    ensure!(
        path.is_absolute(),
        "the Vivian observer executable must have an absolute path"
    );
    let retired = path.with_file_name("pocket-office-popup");
    let path = hook_path_str(path)?;
    ensure!(
        !path.contains(['\n', '\r', '\0']),
        "unexpected control character in observer executable path"
    );
    let commands = ObserverCommands {
        current: format!("{} popup --codex-event", shell_single_quote(path)),
        retired: format!(
            "{} --codex-event",
            shell_single_quote(hook_path_str(&retired)?)
        ),
    };
    let mut doc = text
        .parse::<DocumentMut>()
        .context("invalid Codex TOML; configuration not changed")?;
    if !doc.contains_key("hooks") {
        if !enable {
            return Ok(None);
        }
        let mut implicit = Table::new();
        implicit.set_implicit(true);
        doc.insert("hooks", Item::Table(implicit));
    }
    // Inline arrays of groups and standard [[hooks.EVENT]] entries are both common.
    // Refuse other shapes rather than reserializing them into a different form.
    let hooks = doc
        .get_mut("hooks")
        .and_then(Item::as_table_mut)
        .context("unsupported hooks shape (expected a table); configuration not changed")?;
    let mut changed = false;
    for event in EVENTS {
        if !hooks.contains_key(event) {
            if !enable {
                continue;
            }
            hooks.insert(event, Item::ArrayOfTables(ArrayOfTables::new()));
        }
        let entry = hooks
            .get_mut(event)
            .context("hook table entry disappeared")?;
        let mut kept_current = false;
        let mut prune = Vec::new();
        match entry {
            Item::ArrayOfTables(groups) => {
                for (i, group) in groups.iter().enumerate() {
                    if should_prune(
                        &group.clone().into_inline_table(),
                        &commands,
                        enable,
                        &mut kept_current,
                    )? {
                        prune.push(i);
                    }
                }
                let removed = !prune.is_empty();
                changed |= removed;
                for i in prune.into_iter().rev() {
                    groups.remove(i);
                }
                if enable && !kept_current {
                    groups.push(owned_group(&commands.current).into_table());
                    changed = true;
                } else if removed && groups.is_empty() {
                    hooks.remove(event);
                }
            }
            Item::Value(Value::Array(groups)) => {
                for (i, group) in groups.iter().enumerate() {
                    let group = group
                        .as_inline_table()
                        .context("unsupported hook array entry; configuration not changed")?;
                    if should_prune(group, &commands, enable, &mut kept_current)? {
                        prune.push(i);
                    }
                }
                changed |= !prune.is_empty();
                for i in prune.into_iter().rev() {
                    groups.remove(i);
                }
                if enable && !kept_current {
                    groups.push(Value::InlineTable(owned_group(&commands.current)));
                    changed = true;
                }
            }
            _ => bail!("unsupported hooks.{event} shape; configuration not changed"),
        }
    }
    if hooks.is_empty() && hooks.is_implicit() {
        doc.remove("hooks");
    }
    Ok(changed.then(|| doc.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXISTING: &str = "# stay here\nmodel = 'test'  # exactly as authored\n[features]\nhooks = false\n[projects.'/a']\ntrust_level = 'untrusted'\n[hooks]\nStop = [{matcher='review', hooks=[{type='command', command='echo user'}]}]\n[[hooks.PermissionRequest]]\nmatcher='Read'\n[[hooks.PermissionRequest.hooks]]\ntype='command'\ncommand='user-prompt-notifier'\n";
    fn path() -> &'static Path {
        Path::new("/Applications/Vivian's App/bin/preview")
    }
    #[test]
    fn preserves_existing_hooks_trust_and_formatting_and_round_trips() {
        let installed = edit(EXISTING, true, path()).unwrap().unwrap();
        assert_eq!(edit(&installed, true, path()).unwrap(), None);
        assert!(installed.starts_with("# stay here\nmodel = 'test'  # exactly as authored"));
        let doc: toml::Value = toml::from_str(&installed).unwrap();
        let before: toml::Value = toml::from_str(EXISTING).unwrap();
        for key in ["features", "projects", "model"] {
            assert_eq!(doc[key], before[key]);
        }
        for event in EVENTS {
            let groups = doc["hooks"][event].as_array().unwrap();
            let ours = groups.last().unwrap();
            assert_eq!(ours.as_table().unwrap().len(), 1);
            assert_eq!(ours["hooks"][0]["timeout"].as_integer(), Some(1));
            assert_eq!(
                ours["hooks"][0]["command"].as_str(),
                Some("'/Applications/Vivian'\\''s App/bin/preview' popup --codex-event")
            );
        }
        assert_eq!(edit(&installed, false, path()).unwrap().unwrap(), EXISTING);
    }

    #[test]
    fn upgrades_or_removes_only_the_exact_retired_sibling_observer() {
        let installed = edit(EXISTING, true, path()).unwrap().unwrap();
        let legacy = installed
            .replace("bin/preview", "bin/pocket-office-popup")
            .replace(" popup --codex-event", " --codex-event");
        let migrated = edit(&legacy, true, path()).unwrap().unwrap();
        assert_eq!(edit(&migrated, true, path()).unwrap(), None);
        assert_eq!(edit(&legacy, false, path()).unwrap().unwrap(), EXISTING);
        assert_eq!(
            toml::from_str::<toml::Value>(&migrated).unwrap(),
            toml::from_str::<toml::Value>(&installed).unwrap()
        );
        for mode in [true, false] {
            for ambiguous in [
                legacy.replace("bin/pocket-office-popup", "elsewhere/pocket-office-popup"),
                legacy.replace(MARKER, "someone else's observer"),
                legacy.replacen("timeout = 1", "timeout = 2", 1),
            ] {
                assert!(edit(&ambiguous, mode, path()).is_err());
            }
        }
    }

    #[test]
    fn duplicate_current_and_retired_observers_leave_exactly_one_on_connect() {
        let path = Path::new("/bin/pocket-office");
        let old = owned_group("'/bin/pocket-office-popup' --codex-event");
        let current = owned_group("'/bin/pocket-office' popup --codex-event");
        let fixture = format!("[hooks]\nStop = [{old}, {current}, {current}]\n");
        let migrated = edit(&fixture, true, path).unwrap().unwrap();
        let doc = toml::from_str::<toml::Value>(&migrated).unwrap();
        for event in EVENTS {
            let groups = doc["hooks"][event].as_array().unwrap();
            assert_eq!(groups.len(), 1);
            assert_eq!(
                groups[0]["hooks"][0]["command"].as_str(),
                Some("'/bin/pocket-office' popup --codex-event")
            );
        }
        assert_eq!(edit(&migrated, true, path).unwrap(), None);
        let cleared = edit(&fixture, false, path).unwrap().unwrap();
        let doc = toml::from_str::<toml::Value>(&cleared).unwrap();
        assert!(doc["hooks"]["Stop"].as_array().unwrap().is_empty());
    }

    #[test]
    fn refuses_mixed_ownership_an_unmarked_collision_and_unsupported_shapes() {
        let installed = edit("", true, path()).unwrap().unwrap();
        let tampered = installed.replacen("timeout = 1", "timeout = 20", 1);
        for mode in [true, false] {
            assert!(edit(&tampered, mode, path()).is_err());
            assert!(edit(&installed, mode, Path::new("/moved")).is_err());
            assert!(edit("hooks = false", mode, path()).is_err());
            assert!(edit("[hooks]\nStop = 7", mode, path()).is_err());
            assert!(edit("[hooks]\nStop = [{}]", mode, path()).is_err());
            assert!(edit(&installed.replace(MARKER, "other"), mode, path()).is_err());
        }
        assert!(edit("", true, Path::new("relative/path")).is_err());
    }

    #[test]
    fn failed_or_noop_connection_never_rewrites_the_config_or_backup() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        configure_at(&config, false, path()).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        std::fs::write(&config, EXISTING).unwrap();
        configure_at(&config, true, path()).unwrap();
        let saved = std::fs::read_to_string(&config).unwrap();
        let backup = dir.path().join("config.toml.vivian-companion.bak");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), EXISTING);
        let modified = saved.replacen("timeout = 1", "timeout = 11", 1);
        std::fs::write(&config, &modified).unwrap();
        assert!(configure_at(&config, false, path()).is_err());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), modified);
        assert_eq!(std::fs::read_to_string(backup).unwrap(), EXISTING);
    }
}
