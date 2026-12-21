#[cfg(windows)]
mod pipe;
#[cfg(unix)]
mod socket;

#[cfg(any(unix, windows))]
async fn check_codex_completion(
    mut stream: impl tokio::io::AsyncWrite + Unpin,
    mut events: pixtuoid_core::source::TaggedReceiver,
) {
    use pixtuoid_core::{AgentEvent, Transport};
    use tokio::io::AsyncWriteExt;

    for name in ["PostToolUse", "Stop"] {
        let msg = serde_json::json!({
            "hook_event_name":name, "session_id":"fixture", "_pixtuoid_source":"codex"
        });
        stream
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .unwrap();
    }
    drop(stream);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        assert!(matches!(
            events.recv().await,
            Some((Transport::Hook, AgentEvent::Identity { .. }))
        ));
        assert!(matches!(
            events.recv().await,
            Some((
                Transport::Hook,
                AgentEvent::CodexToolFinished {
                    tool_use_id: None,
                    ..
                }
            ))
        ));
        assert!(matches!(
            events.recv().await,
            Some((
                Transport::Hook,
                AgentEvent::ActivityEnd {
                    tool_use_id: None,
                    ..
                }
            ))
        ));
    })
    .await
    .unwrap();
}
