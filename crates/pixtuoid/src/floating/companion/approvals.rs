//! A read-only observer of Claude Code's documented `claude agents --json` status view.
//! No hooks, transcripts, daemon startup, prompt responses, or Pocket Office socket.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::watch;

const HINT_INTERVAL: Duration = Duration::from_secs(2);
const FALLBACK_INTERVAL: Duration = Duration::from_secs(8);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(60);
const CLI_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_OUTPUT: usize = 256 * 1024;
const CANCEL_INTERVAL: Duration = Duration::from_millis(40);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) source: &'static str,
    pub(super) title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Unavailable,
    Ready(Vec<Request>),
}

pub(super) struct Feed {
    status: Status,
    worker: Option<Worker>,
    stopped: Arc<AtomicBool>,
}

struct Worker {
    stop: mpsc::Sender<()>,
    results: watch::Receiver<Status>,
    thread: thread::JoinHandle<()>,
}

impl Feed {
    pub(super) fn new() -> Self {
        Self {
            status: Status::Unavailable,
            worker: None,
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn status(&self) -> &Status {
        &self.status
    }

    pub(super) fn refresh(&mut self) {
        if let Some(worker) = &mut self.worker {
            match worker.results.has_changed() {
                Ok(true) => self.status = worker.results.borrow_and_update().clone(),
                Ok(false) => (),
                Err(_) => {
                    self.status = Status::Unavailable;
                    self.worker = None;
                }
            }
            return;
        }
        let stopped = self.stopped.clone();
        let (stop, on_stop) = mpsc::channel();
        let (publish, results) = watch::channel(Status::Unavailable);
        if let Ok(thread) = thread::Builder::new()
            .name("claude-status".into())
            .spawn(move || observe(stopped, on_stop, publish))
        {
            self.worker = Some(Worker {
                stop,
                results,
                thread,
            });
        }
    }
}

fn observe(stopped: Arc<AtomicBool>, on_stop: mpsc::Receiver<()>, publish: watch::Sender<Status>) {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".claude")))
        .map(|p| p.join("sessions"));
    let mut last_probe: Option<Instant> = None;
    let mut previous = None;
    let mut status = Status::Unavailable;
    loop {
        let hint = dir.as_deref().and_then(registry);
        if last_probe
            .is_none_or(|at| needs_probe(previous.as_ref(), hint.as_ref(), &status, at.elapsed()))
        {
            last_probe = Some(Instant::now());
            status = executable().map_or(Status::Unavailable, |path| {
                let mut command = Command::new(path);
                command
                    .args(["agents", "--json"])
                    .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
                probe(&mut command, &stopped, CLI_TIMEOUT)
            });
            if publish.send(status.clone()).is_err() {
                break;
            }
        }
        previous = hint;
        if on_stop.recv_timeout(HINT_INTERVAL) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hint {
    Quiet,
    Permission,
    OtherWait,
    UnknownWait,
}
type Hints = BTreeMap<u32, Hint>;

fn needs_probe(
    before: Option<&Hints>,
    now: Option<&Hints>,
    status: &Status,
    elapsed: Duration,
) -> bool {
    let fallback = now.is_none_or(|map| map.values().any(|h| *h == Hint::UnknownWait))
        || !matches!(status, Status::Ready(rows) if rows.is_empty());
    before != now
        || elapsed
            >= if fallback {
                FALLBACK_INTERVAL
            } else {
                RECONCILE_INTERVAL
            }
}

// The per-PID registry is only a wakeup hint, never the authority for an approval. Unfamiliar
// schemas fall back to the supported command. Do not open transcripts or sibling credentials.
fn registry(dir: &Path) -> Option<Hints> {
    const MAX_RECORD: u64 = 16 * 1024;
    const MAX_ROWS: usize = 512;
    #[derive(Deserialize)]
    struct Signal {
        pid: u32,
        status: String,
        #[serde(rename = "waitingFor")]
        waiting: Option<String>,
    }
    let mut hints = Hints::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        let Some(pid) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if path.extension().is_none_or(|s| s != "json") || !entry.file_type().ok()?.is_file() {
            continue;
        }
        if hints.len() >= MAX_ROWS {
            return None;
        }
        let mut data = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(MAX_RECORD + 1)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() as u64 > MAX_RECORD {
            return None;
        }
        let row: Signal = serde_json::from_slice(&data).ok()?;
        if row.pid != pid || pid == 0 {
            return None;
        }
        let hint = match (row.status.as_str(), row.waiting.as_deref()) {
            ("idle" | "busy", _) => Hint::Quiet,
            ("waiting", Some("permission prompt" | "sandbox request")) => Hint::Permission,
            ("waiting", Some("worker request" | "dialog open" | "input needed")) => Hint::OtherWait,
            ("waiting", _) => Hint::UnknownWait,
            _ => return None,
        };
        hints.insert(pid, hint);
    }
    Some(hints)
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            drop(worker.stop);
            let _ = worker.thread.join();
        }
    }
}

fn executable() -> Option<PathBuf> {
    let from_path = which::which("claude").ok().filter(|p| p.is_absolute());
    // Finder-launched apps usually do not inherit the interactive shell's PATH.
    from_path.or_else(|| {
        let name = if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        };
        let native = std::env::home_dir()?.join(".local").join("bin").join(name);
        native.is_file().then_some(native)
    })
}

#[cfg(unix)]
fn probe(command: &mut Command, stopped: &AtomicBool, timeout: Duration) -> Status {
    use std::io::ErrorKind;
    use std::os::{fd::OwnedFd, unix::net::UnixStream};

    if stopped.load(Ordering::Relaxed) {
        return Status::Unavailable;
    }
    let Ok((mut output, child_end)) = UnixStream::pair() else {
        return Status::Unavailable;
    };
    if output.set_read_timeout(Some(CANCEL_INTERVAL)).is_err() {
        return Status::Unavailable;
    }
    let deadline = Instant::now() + timeout;
    let launched = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(child_end)))
        .spawn();
    // Command is reusable and keeps a copy of its stdout handle until replaced.
    command.stdout(Stdio::null());
    let Ok(mut child) = launched else {
        return Status::Unavailable;
    };
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    let mut eof = false;
    loop {
        if stopped.load(Ordering::Relaxed) || Instant::now() >= deadline {
            break;
        }
        if !eof {
            match output.read(&mut chunk) {
                Ok(0) => eof = true,
                Ok(n) if data.len() + n <= MAX_OUTPUT => data.extend_from_slice(&chunk[..n]),
                Ok(_) => break,
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::Interrupted | ErrorKind::TimedOut | ErrorKind::WouldBlock
                    ) => {}
                Err(_) => break,
            }
        }
        match child.try_wait() {
            Ok(Some(exit)) if !exit.success() => return Status::Unavailable,
            Ok(Some(_)) if eof => return decode(&data),
            Ok(None) if eof => thread::sleep(CANCEL_INTERVAL),
            Ok(_) => (),
            Err(_) => break,
        }
    }
    // No detached pipe reader can hang if a descendant inherits stdout; we close our
    // local socket and only terminate/reap the one status command we created.
    let _ = child.kill();
    let _ = child.wait();
    Status::Unavailable
}

#[cfg(not(unix))]
fn probe(command: &mut Command, stopped: &AtomicBool, timeout: Duration) -> Status {
    if stopped.load(Ordering::Relaxed) {
        return Status::Unavailable;
    }
    let deadline = Instant::now() + timeout;
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Status::Unavailable;
    };
    let (send, recv) = mpsc::channel();
    let reader = child.stdout.take().and_then(|stdout| {
        thread::Builder::new()
            .name("claude-status-output".into())
            .spawn(move || {
                let mut data = Vec::new();
                // Drain while the process runs: a full pipe must not deadlock a legitimate multi-session list.
                let result = stdout.take(MAX_OUTPUT as u64 + 1).read_to_end(&mut data);
                let status = if result.is_ok() && data.len() <= MAX_OUTPUT {
                    decode(&data)
                } else {
                    Status::Unavailable
                };
                let _ = send.send(status);
            })
            .ok()
    });
    while reader.is_some() && !stopped.load(Ordering::Relaxed) && Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(exit)) if exit.success() => {
                return recv
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(Status::Unavailable);
            }
            Ok(Some(_)) => return Status::Unavailable,
            Ok(None) => thread::sleep(
                CANCEL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
            ),
            Err(_) => break,
        }
    }
    // Only our one-shot status command can be killed, never a running session.
    let _ = child.kill();
    let _ = child.wait();
    Status::Unavailable
}

fn decode(bytes: &[u8]) -> Status {
    #[derive(Deserialize)]
    struct Row {
        pid: Option<u32>,
        status: Option<String>,
        state: Option<String>,
        #[serde(rename = "waitingFor")]
        waiting_for: Option<String>,
    }
    let Ok(rows) = serde_json::from_slice::<Vec<Row>>(bytes) else {
        return Status::Unavailable;
    };
    let mut requests = BTreeMap::new();
    for row in rows {
        let pid = row.pid.filter(|p| *p != 0);
        let (pid, reason) = match (pid, row.status.as_deref(), row.waiting_for.as_deref()) {
            (Some(pid), Some("waiting"), Some("permission prompt")) => {
                (pid, "Permission requested")
            }
            (Some(pid), Some("waiting"), Some("sandbox request")) => (pid, "Sandbox permission"),
            (Some(_), Some("waiting"), Some("input needed" | "worker request" | "dialog open"))
            | (Some(_), Some("busy" | "idle"), _) => continue,
            // The supported list can also return stopped background jobs with no live process.
            (None, None, _)
                if matches!(
                    row.state.as_deref(),
                    Some("working" | "blocked" | "done" | "failed" | "stopped")
                ) =>
            {
                continue
            }
            _ => return Status::Unavailable,
        };
        requests.insert(
            pid,
            Request {
                source: "Claude Code",
                title: format!("{reason} · PID {pid}"),
            },
        );
    }
    Status::Ready(requests.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_is_a_change_hint_not_a_second_source_of_truth() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("42.json");
        std::fs::write(&file, br#"{"pid":42,"status":"idle","name":"not read"}"#).unwrap();
        std::fs::write(dir.path().join("42.key"), "never a status source").unwrap();
        let idle = registry(dir.path()).unwrap();
        std::fs::write(&file, br#"{"pid":42,"status":"busy","name":"changed"}"#).unwrap();
        assert_eq!(registry(dir.path()).unwrap(), idle);
        std::fs::write(
            &file,
            br#"{"pid":42,"status":"waiting","waitingFor":"permission prompt"}"#,
        )
        .unwrap();
        let waiting = registry(dir.path()).unwrap();
        assert_ne!(waiting, idle);
        let clear = Status::Ready(vec![]);
        assert!(!needs_probe(
            Some(&idle),
            Some(&idle),
            &clear,
            FALLBACK_INTERVAL
        ));
        assert!(needs_probe(
            Some(&idle),
            Some(&waiting),
            &clear,
            Duration::ZERO
        ));
        assert!(needs_probe(
            Some(&idle),
            Some(&idle),
            &clear,
            RECONCILE_INTERVAL
        ));
        assert!(needs_probe(None, None, &clear, FALLBACK_INTERVAL));
        std::fs::write(&file, b"broken").unwrap();
        assert!(registry(dir.path()).is_none());
    }

    #[test]
    fn only_explicit_live_permission_waits_are_listed_without_private_content() {
        let rows = br#"[
            {"pid":42,"status":"waiting","waitingFor":"permission prompt","name":"secret","cwd":"/private/path","sessionId":"private"},
            {"pid":14,"status":"busy","waitingFor":"permission prompt"},
            {"pid":18,"status":"idle"},
            {"pid":21,"status":"waiting","waitingFor":"input needed"},
            {"pid":26,"status":"waiting","waitingFor":"dialog open"},
            {"state":"blocked"},
            {"pid":42,"status":"waiting","waitingFor":"permission prompt"}
        ]"#;
        assert_eq!(
            decode(rows),
            Status::Ready(vec![Request {
                source: "Claude Code",
                title: "Permission requested · PID 42".into()
            }])
        );
        assert_eq!(
            decode(br#"[{"pid":42,"status":"busy"}]"#),
            Status::Ready(vec![])
        );
    }

    #[test]
    fn ambiguous_or_malformed_data_is_not_a_clear_signal() {
        for bad in [
            &b"not json"[..],
            &br#"{"status":"idle"}"#[..],
            &br#"[{"pid":42,"status":"waiting"}]"#[..],
            &br#"[{"pid":42,"status":"unknown"}]"#[..],
            &br#"[{"status":"waiting","waitingFor":"permission prompt"}]"#[..],
        ] {
            assert_eq!(decode(bad), Status::Unavailable);
        }
        assert_eq!(decode(b"[]"), Status::Ready(vec![]));
    }

    #[cfg(unix)]
    #[test]
    fn hung_failed_and_oversized_helpers_never_report_a_clear_queue() {
        let stopped = AtomicBool::new(false);
        for script in ["exit 1", "exec sleep 6", "head -c 300000 /dev/zero"] {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]);
            assert_eq!(
                probe(&mut command, &stopped, Duration::from_millis(80)),
                Status::Unavailable
            );
        }
    }
}
