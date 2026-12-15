//! A passive, same-user datagram lane. No normal Pocket Office socket,
//! transcript, approval response, command arguments, or on-disk event history.

#[cfg(unix)]
pub(super) use local::{forward, Listener};

#[cfg(not(unix))]
pub(super) struct Listener;
#[cfg(not(unix))]
impl Listener {
    pub(super) fn open() -> std::io::Result<Option<Self>> {
        Ok(None)
    }
    pub(super) fn requests(&mut self) -> Vec<super::approvals::Request> {
        Vec::new()
    }
}

#[cfg(unix)]
mod local {
    use super::super::approvals::Request;
    use serde::{Deserialize, Serialize};
    use std::collections::VecDeque;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read as _};
    use std::os::unix::fs::{
        DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, OpenOptionsExt as _,
    };
    use std::os::unix::net::UnixDatagram;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    const SOCKET: &str = "approvals.sock";
    const MAX_HOOK_BYTES: u64 = 256 * 1024;
    const MAX_DATAGRAM: usize = 2048;
    pub(super) const MAX_PENDING: usize = 64;
    const MAX_PER_TICK: usize = 256;
    // If an approval's terminal is killed there may be no matching stop hook.
    pub(super) const STALE_AFTER: Duration = Duration::from_secs(60 * 60);

    fn uid() -> u32 {
        // SAFETY: geteuid takes no arguments and has no preconditions.
        unsafe { libc::geteuid() }
    }

    fn directory() -> PathBuf {
        // GUI and a sandboxed CLI can have different TMPDIR settings. The
        // private, ownership-checked directory must have one shared name.
        Path::new("/tmp").join(format!("pocket-office-popup-{}", uid()))
    }

    fn private_directory(dir: &Path) -> io::Result<()> {
        let m = fs::symlink_metadata(dir)?;
        if !m.is_dir() || m.uid() != uid() || m.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "not a private popup directory",
            ));
        }
        Ok(())
    }

    #[derive(Serialize, Deserialize)]
    pub(super) enum Event {
        Ask,
        Executed,
        End,
    }

    #[derive(Serialize, Deserialize)]
    pub(super) struct Notice {
        event: Event,
        session: String,
        call: Option<String>,
        tool: Option<String>,
        project: Option<String>,
    }

    fn identifier(value: Option<&str>) -> Option<String> {
        let s = value?;
        (!s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c)))
        .then(|| s.to_owned())
    }

    fn label(value: Option<&str>) -> Option<String> {
        let s: String = value?
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
            .take(48)
            .collect();
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_owned())
    }

    pub(super) fn decode(bytes: &[u8]) -> Option<Notice> {
        let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let get = |key| v.get(key).and_then(|s| s.as_str());
        let event = match get("hook_event_name")? {
            "PermissionRequest" => Event::Ask,
            "PostToolUse" => Event::Executed,
            "Stop" | "UserPromptSubmit" => Event::End,
            _ => return None,
        };
        Some(Notice {
            event,
            session: identifier(get("session_id"))?,
            call: identifier(get("tool_use_id").or_else(|| get("call_id"))),
            tool: label(get("tool_name")),
            project: label(get("cwd").and_then(|s| Path::new(s).file_name()?.to_str())),
        })
    }

    fn sender(dir: &Path) -> io::Result<UnixDatagram> {
        private_directory(dir)?;
        let sock = UnixDatagram::unbound()?;
        sock.set_nonblocking(true)?;
        sock.connect(dir.join(SOCKET))?;
        Ok(sock)
    }

    #[cfg(test)]
    pub(super) fn send(dir: &Path, n: &Notice) -> io::Result<()> {
        sender(dir)?.send(&serde_json::to_vec(n)?)?;
        Ok(())
    }

    pub(crate) fn forward() {
        let Ok(sock) = sender(&directory()) else {
            return;
        };
        // Codex may feed stdin from a pipe. The observer never waits on it
        // beyond this budget, even if its parent dies before closing stdin.
        const HOOK_BUDGET: Duration = Duration::from_millis(180);
        if std::thread::Builder::new()
            .spawn(|| {
                std::thread::sleep(HOOK_BUDGET);
                std::process::exit(0);
            })
            .is_err()
        {
            return;
        }
        let mut raw = Vec::new();
        if io::stdin()
            .take(MAX_HOOK_BYTES + 1)
            .read_to_end(&mut raw)
            .is_err()
            || raw.len() as u64 > MAX_HOOK_BYTES
        {
            return;
        }
        if let Some(message) = decode(&raw).and_then(|n| serde_json::to_vec(&n).ok()) {
            let _ = sock.send(&message);
        }
    }

    struct Waiting {
        session: String,
        call: Option<String>,
        since: Instant,
        tool: Option<String>,
        title: String,
    }
    #[derive(Default)]
    pub(super) struct Pending(VecDeque<Waiting>);

    impl Pending {
        pub(super) fn apply(&mut self, n: Notice, now: Instant) {
            match n.event {
                Event::Ask => {
                    let replay = n.call.as_ref().and_then(|id| {
                        self.0
                            .iter()
                            .position(|w| w.session == n.session && w.call.as_ref() == Some(id))
                    });
                    if self.0.len() >= MAX_PENDING && replay.is_none() {
                        return;
                    }
                    let project = n.project.unwrap_or_else(|| {
                        let suffix = n.session.chars().rev().take(8).collect::<Vec<_>>();
                        format!("session {}", suffix.into_iter().rev().collect::<String>())
                    });
                    let title = format!(
                        "{project} · {}",
                        n.tool.as_deref().unwrap_or("Permission requested")
                    );
                    let waiting = Waiting {
                        session: n.session,
                        call: n.call,
                        since: now,
                        tool: n.tool,
                        title,
                    };
                    if let Some(index) = replay {
                        self.0[index] = waiting;
                    } else {
                        self.0.push_back(waiting);
                    }
                }
                Event::End => self.0.retain(|w| w.session != n.session),
                Event::Executed => {
                    // An ask can lack an ID even when its completion has one.
                    // Fall back only to the oldest anonymous ask for this tool.
                    let mut candidates = self
                        .0
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| w.session == n.session);
                    let matched = n
                        .call
                        .as_ref()
                        .and_then(|id| {
                            candidates
                                .clone()
                                .find(|(_, w)| w.call.as_ref() == Some(id))
                        })
                        .or_else(|| {
                            n.tool.as_ref().and_then(|tool| {
                                candidates.find(|(_, w)| {
                                    w.call.is_none() && w.tool.as_ref() == Some(tool)
                                })
                            })
                        });
                    if let Some((index, _)) = matched {
                        self.0.remove(index);
                    }
                }
            }
        }

        pub(super) fn list(&mut self, now: Instant) -> Vec<Request> {
            self.0
                .retain(|w| now.saturating_duration_since(w.since) < STALE_AFTER);
            self.0
                .iter()
                .map(|w| Request {
                    source: "Codex",
                    title: w.title.clone(),
                })
                .collect()
        }
    }

    pub(crate) struct Listener {
        socket: UnixDatagram,
        path: PathBuf,
        _owner: File,
        pending: Pending,
    }

    impl Listener {
        pub(crate) fn open() -> io::Result<Option<Self>> {
            Self::in_dir(&directory()).map(Some)
        }

        pub(in crate::floating::companion) fn in_dir(dir: &Path) -> io::Result<Self> {
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e),
            }
            private_directory(dir)?;
            let owner = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(dir.join("owner.lock"))?;
            owner.try_lock().map_err(|e| match e {
                fs::TryLockError::WouldBlock => {
                    io::Error::new(io::ErrorKind::AlreadyExists, "Vivian popup is already open")
                }
                fs::TryLockError::Error(e) => e,
            })?;
            let path = dir.join(SOCKET);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_socket() && m.uid() == uid() => fs::remove_file(&path)?,
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected listener path",
                    ))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
            let socket = UnixDatagram::bind(&path)?;
            socket.set_nonblocking(true)?;
            Ok(Self {
                socket,
                path,
                _owner: owner,
                pending: Pending::default(),
            })
        }

        pub(crate) fn requests(&mut self) -> Vec<Request> {
            let now = Instant::now();
            let mut buf = [0; MAX_DATAGRAM + 1];
            for _ in 0..MAX_PER_TICK {
                let Ok(count) = self.socket.recv(&mut buf) else {
                    break;
                };
                if count <= MAX_DATAGRAM {
                    if let Ok(n) = serde_json::from_slice(&buf[..count]) {
                        self.pending.apply(n, now);
                    }
                }
            }
            self.pending.list(now)
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::local::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Instant;

    fn hook(
        pending: &mut Pending,
        now: Instant,
        event: &str,
        tool: &str,
        project: &str,
        id: Option<&str>,
    ) {
        let notice = serde_json::json!({
            "hook_event_name": event, "session_id": "session-a", "tool_name": tool,
            "cwd": format!("/work/{project}"), "tool_use_id": id,
        });
        pending.apply(decode(&serde_json::to_vec(&notice).unwrap()).unwrap(), now);
    }

    fn titles(pending: &mut Pending, now: Instant) -> Vec<String> {
        pending.list(now).into_iter().map(|p| p.title).collect()
    }

    #[test]
    fn anonymous_asks_at_the_same_tick_are_fifo_and_finish_one_at_a_time() {
        let mut p = Pending::default();
        let t = Instant::now();
        hook(&mut p, t, "PermissionRequest", "Bash", "first", None);
        hook(&mut p, t, "PermissionRequest", "Read", "second", None);
        hook(&mut p, t, "PermissionRequest", "Bash", "third", None);
        assert_eq!(
            titles(&mut p, t),
            ["first · Bash", "second · Read", "third · Bash"]
        );
        hook(&mut p, t, "PostToolUse", "Bash", "", None);
        assert_eq!(titles(&mut p, t), ["second · Read", "third · Bash"]);
        hook(
            &mut p,
            t,
            "PostToolUse",
            "Bash",
            "",
            Some("assigned-at-completion"),
        );
        assert_eq!(titles(&mut p, t), ["second · Read"]);
    }

    #[test]
    fn execution_prefers_exact_id_and_never_clears_an_unrelated_identified_call() {
        let mut p = Pending::default();
        let t = Instant::now();
        hook(&mut p, t, "PermissionRequest", "Bash", "anonymous", None);
        hook(
            &mut p,
            t,
            "PermissionRequest",
            "Bash",
            "identified",
            Some("u1"),
        );
        hook(
            &mut p,
            t,
            "PermissionRequest",
            "Bash",
            "identified",
            Some("u1"),
        );
        hook(&mut p, t, "PermissionRequest", "Read", "other", Some("u2"));
        hook(&mut p, t, "PostToolUse", "Bash", "", Some("u1"));
        assert_eq!(titles(&mut p, t), ["anonymous · Bash", "other · Read"]);
        hook(&mut p, t, "PostToolUse", "Read", "", Some("u3"));
        hook(&mut p, t, "PostToolUse", "Read", "", None);
        assert_eq!(titles(&mut p, t), ["anonymous · Bash", "other · Read"]);
    }

    #[test]
    fn anonymous_asks_remain_bounded_and_never_displace_waiting_requests() {
        let mut p = Pending::default();
        let t = Instant::now();
        for i in 0..=MAX_PENDING {
            hook(&mut p, t, "PermissionRequest", "Read", &i.to_string(), None);
        }
        let items = titles(&mut p, t);
        assert_eq!(items.len(), MAX_PENDING);
        assert_eq!(items[0], "0 · Read");
        assert_eq!(
            items[MAX_PENDING - 1],
            format!("{} · Read", MAX_PENDING - 1)
        );
    }

    #[test]
    fn real_permission_events_survive_a_second_popup_and_never_disclose_arguments() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut listener = Listener::in_dir(dir.path()).unwrap();
        assert!(Listener::in_dir(dir.path()).is_err());
        let input = br#"{"hook_event_name":"PermissionRequest","session_id":"session-one","cwd":"/secret/payroll","tool_name":"Bash","tool_use_id":"u1","tool_input":{"command":"do-not-send"}}"#;
        let msg = decode(input).unwrap();
        let wire = serde_json::to_string(&msg).unwrap();
        assert!(!wire.contains("do-not-send") && !wire.contains("/secret/"));
        send(dir.path(), &msg).unwrap();
        let list = listener.requests();
        assert_eq!(list.len(), 1);
        assert!(list[0].title.contains("payroll") && list[0].title.contains("Bash"));
        let unrelated =
            br#"{"hook_event_name":"PostToolUse","session_id":"session-one","tool_use_id":"u2"}"#;
        send(dir.path(), &decode(unrelated).unwrap()).unwrap();
        assert_eq!(listener.requests().len(), 1);
        let done =
            br#"{"hook_event_name":"PostToolUse","session_id":"session-one","tool_use_id":"u1"}"#;
        send(dir.path(), &decode(done).unwrap()).unwrap();
        assert!(listener.requests().is_empty());
        drop(listener);
        assert!(Listener::in_dir(dir.path()).is_ok());
    }

    #[test]
    fn silence_cannot_raise_a_hand_and_stale_requests_expire() {
        assert!(decode(br#"{"hook_event_name":"PreToolUse","session_id":"s","tool_input":{"sandbox_permissions":"require_escalated"}}"#).is_none());
        assert!(decode(br#"{"hook_event_name":"PermissionRequest"}"#).is_none());
        let mut pending = Pending::default();
        let t = Instant::now();
        let request =
            decode(br#"{"hook_event_name":"PermissionRequest","session_id":"s"}"#).unwrap();
        pending.apply(request, t);
        assert_eq!(pending.list(t).len(), 1);
        assert!(pending.list(t + STALE_AFTER).is_empty());
    }
}
