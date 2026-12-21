use super::{illustrated_cast, org_lineage::Lineage, tracking::Coverage};
use anyhow::{anyhow, ensure, Context, Result};
use pixtuoid_core::{
    source::registry::descriptor_for,
    state::{ActivityState, AgentSlot},
    AgentId, SceneState,
};
use serde::Deserialize;
mod vault;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    pub lead: Person,
    pub partner: Person,
    #[serde(default)]
    pub specialists: Vec<Person>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Person {
    // A stable key survives display-name edits and reordering in the vault.
    #[serde(skip)]
    record_id: Option<String>,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub workflows: Vec<String>,
    pub avatar: Option<String>,
    #[serde(default)]
    pub sessions: Vec<String>,
    pub office_alias: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    Lead,
    Partner,
    Specialist(usize),
    Unbound,
}

impl Profile {
    // This is a small local display profile, not an arbitrary transcript or stream.
    const MAX_BYTES: u64 = 128 * 1024;

    fn read_text(path: &Path) -> Result<String> {
        ensure!(
            std::fs::metadata(path)?.is_file(),
            "org profile must be a regular file"
        );
        let mut text = String::new();
        File::open(path)?
            .take(Self::MAX_BYTES + 1)
            .read_to_string(&mut text)
            .context("could not read org profile")?;
        Ok(text)
    }

    pub(super) fn load(path: &Path) -> Result<Self> {
        Self::parse(&Self::read_text(path)?)
    }

    fn parse(text: &str) -> Result<Self> {
        ensure!(
            text.len() as u64 <= Self::MAX_BYTES,
            "org profile too large"
        );
        // TOML's Display includes source excerpts, which may contain private workflows.
        let profile = vault::resolve(text)?;
        let mut names = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut aliases = BTreeSet::new();
        for (_, p) in profile.people() {
            let safe = |s: &str| !s.trim().is_empty() && crate::strip_control_chars(s) == s;
            ensure!(
                safe(&p.name) && safe(&p.role) && names.insert(p.name.trim().to_lowercase()),
                "org profile requires distinct names and nonempty roles"
            );
            ensure!(
                (p.scope.is_empty() || safe(&p.scope))
                    && p.workflows.iter().all(|w| safe(w))
                    && p.avatar.as_deref().is_none_or(safe),
                "invalid org profile description"
            );
            ensure!(
                p.office_alias
                    .as_deref()
                    .is_none_or(|a| safe(a) && aliases.insert(a)),
                "org profile requires distinct office aliases"
            );
            for key in &p.sessions {
                ensure!(
                    key.split_once(':')
                        .is_some_and(|(s, id)| descriptor_for(s).is_some() && safe(id))
                        && keys.insert(key),
                    "org profile requires unique source:session bindings"
                );
            }
        }
        Ok(profile)
    }

    fn people(&self) -> impl Iterator<Item = (Owner, &Person)> {
        [(Owner::Lead, &self.lead), (Owner::Partner, &self.partner)]
            .into_iter()
            .chain(
                self.specialists
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (Owner::Specialist(i), p)),
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LiveRow {
    pub id: AgentId,
    pub generation: SystemTime,
    pub owner: Owner,
    pub depth: usize,
    pub label: String,
    pub status: &'static str,
    pub spawned: bool,
    pub linkable: bool,
}

fn session_identity(slot: &AgentSlot) -> bool {
    // Some sources use the workspace itself as a fallback session key.
    !slot.session_id.trim().is_empty() && Path::new(slot.session_id.as_ref()) != slot.cwd.as_ref()
}

fn resolves_alias(slot: &AgentSlot, aliases: &BTreeMap<String, String>) -> bool {
    let label = slot.label.as_ref();
    if slot.parent_id.is_some()
        || slot.unknown_cwd
        || crate::runtime::RECURRING_AGENT_NAMES.contains(&label)
    {
        return false;
    }
    let Some(source) = descriptor_for(&slot.source) else {
        return false;
    };
    let Some(base) = slot.cwd.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    // Require the exact source-prefixed root alias, *and* its actual office name.
    // A resident key or matching project name alone is never a person's identity.
    aliases
        .get(&format!("{}·{base}", source.label_prefix))
        .is_some_and(|s| s == label)
}

pub(super) fn live_rows(
    profile: Option<&Profile>,
    scene: &SceneState,
    aliases: &BTreeMap<String, String>,
    coverage: &Coverage,
    lineage: &Lineage,
) -> Vec<LiveRow> {
    let live: BTreeMap<_, _> = scene
        .agents
        .iter()
        .filter(|(id, slot)| {
            slot.exiting_at.is_none()
                && scene.is_live_generation(**id, slot.created_at)
                && coverage.observes(&slot.source)
        })
        .map(|(&id, slot)| (id, slot))
        .collect();
    let mut bound = BTreeMap::new();
    if let Some(p) = profile {
        let sessions: BTreeMap<_, _> = p
            .people()
            .flat_map(|(owner, p)| {
                p.sessions
                    .iter()
                    .filter_map(move |key| key.split_once(':').map(|key| (key, owner)))
            })
            .collect();
        // Name-only fallback is disallowed, including for a configured alias that
        // survived on two live roots while the display resolver was reassigning it.
        let mut root_counts = BTreeMap::new();
        for slot in live.values().filter(|s| lineage.can_be_root(s)) {
            *root_counts.entry(slot.label.as_ref()).or_insert(0usize) += 1;
        }
        let profile_aliases: BTreeMap<_, _> = p
            .people()
            .filter_map(|(who, p)| p.office_alias.as_deref().map(|a| (a, who)))
            .collect();
        for (&id, slot) in &live {
            let key = (slot.source.as_ref(), slot.session_id.as_ref());
            let label = slot.label.as_ref();
            let owner = sessions
                .get(&key)
                .filter(|_| session_identity(slot))
                .or_else(|| {
                    (lineage.can_be_root(slot)
                        && root_counts.get(label) == Some(&1)
                        && resolves_alias(slot, aliases))
                    .then(|| profile_aliases.get(label))
                    .flatten()
                });
            if let Some(who) = owner {
                bound.insert(id, *who);
            }
        }
    }

    let mut parents: BTreeMap<_, _> = live
        .iter()
        .filter_map(|(&id, s)| {
            if bound.contains_key(&id) {
                return None;
            }
            let parent = if let Some(parent) = s.parent_id {
                // A retained child must never report to a later incarnation of the same parent id.
                (live.get(&parent)?.created_at <= s.created_at).then_some(parent)?
            } else {
                // A first inventory may discover helpers before their parent. Pin the
                // generation seen together with the child, not the enumeration order.
                let (parent, generation) = lineage.parent(s)?;
                (Some(live.get(&parent)?.created_at) == generation).then_some(parent)?
            };
            Some((id, parent))
        })
        .collect();
    // Drop only corrupt cycle edges. Real branches hanging off the malformed
    // component can still be displayed, and a deep chain never recurses.
    let mut visited = BTreeSet::new();
    for &id in live.keys() {
        let mut chain = Vec::new();
        let mut cursor = id;
        while visited.insert(cursor) {
            chain.push(cursor);
            let Some(next) = parents.get(&cursor) else {
                break;
            };
            cursor = *next;
        }
        if parents.contains_key(&cursor) {
            if let Some(start) = chain.iter().position(|id| *id == cursor) {
                for node in &chain[start..] {
                    parents.remove(node);
                }
            }
        }
    }
    let mut children = BTreeMap::<_, Vec<_>>::new();
    for (&id, &parent) in &parents {
        children.entry(parent).or_default().push(id);
    }
    let mut roots: Vec<_> = live
        .keys()
        .filter(|id| !parents.contains_key(id))
        .map(|&id| (bound.get(&id).copied().unwrap_or(Owner::Unbound), id))
        .collect();
    roots.sort_unstable();
    let mut rows = Vec::with_capacity(live.len());
    for (owner, id) in roots {
        let mut stack = vec![(id, 0)];
        while let Some((node, depth)) = stack.pop() {
            let s = live[&node];
            let spawned = (s.parent_id.is_some() || lineage.parent(s).is_some())
                && !bound.contains_key(&node);
            // Never paint arbitrary raw labels (paths, UUIDs or session data). The
            // office's allow-listed cast names and explicitly configured member names suffice.
            let label = bound
                .get(&node)
                .and_then(|w| {
                    profile?
                        .people()
                        .find(|(who, _)| who == w)
                        .map(|(_, p)| p.name.as_str())
                })
                .or_else(|| illustrated_cast::canonical(&s.label))
                .unwrap_or(if spawned {
                    "Helper bot"
                } else {
                    "Office session"
                })
                .to_owned();
            let status = match s.state {
                ActivityState::Active { .. } => "Working",
                ActivityState::Waiting { .. } => "Waiting",
                ActivityState::Idle => "Idle",
            };
            rows.push(LiveRow {
                id: node,
                generation: s.created_at,
                owner,
                depth,
                label,
                status,
                spawned,
                linkable: owner == Owner::Unbound
                    && !spawned
                    && lineage.can_be_root(s)
                    && session_identity(s),
            });
            if let Some(kids) = children.get(&node) {
                stack.extend(kids.iter().rev().map(|&k| (k, depth + 1)));
            }
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)] // Click-time generation and scene are independent checks.
pub(super) fn prepare_link(
    path: &Path,
    expected: &Profile,
    owner: Owner,
    id: AgentId,
    created_at: SystemTime,
    scene: &SceneState,
    aliases: &BTreeMap<String, String>,
    coverage: &Coverage,
    lineage: &Lineage,
) -> Result<impl FnOnce() -> Result<Profile> + Send + use<>> {
    ensure!(
        expected.people().any(|(who, _)| who == owner),
        "Choose a current team member"
    );
    ensure!(
        live_rows(Some(expected), scene, aliases, coverage, lineage)
            .iter()
            .any(|r| r.id == id && r.generation == created_at && r.linkable),
        "That session is no longer available to link"
    );
    let slot = &scene.agents[&id];
    let session = format!("{}:{}", slot.source, slot.session_id);
    let expected = expected.clone();
    let path = path.to_owned();
    Ok(move || write_link(&path, &expected, owner, &session))
}

fn write_link(path: &Path, expected: &Profile, owner: Owner, session: &str) -> Result<Profile> {
    let lock =
        crate::install::io::lock_config(path).map_err(|_| anyhow!("Could not lock org profile"))?;
    let contents =
        Profile::read_text(lock.target()).map_err(|_| anyhow!("Could not read org profile"))?;
    ensure!(
        Profile::parse(&contents)? == *expected,
        "Org profile changed; reopen the chart"
    );
    let mut doc = contents
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| anyhow!("Invalid org profile TOML"))?;
    let key = expected
        .people()
        .find(|(who, _)| *who == owner)
        .and_then(|(_, p)| p.record_id.as_deref());
    let person = if let Some(key) = key {
        let links = doc
            .entry("links")
            .or_insert_with(toml_edit::table)
            .as_table_mut()
            .context("Invalid local links")?;
        Some(links.entry(key).or_insert_with(toml_edit::table))
    } else {
        match owner {
            Owner::Lead => doc.get_mut("lead"),
            Owner::Partner => doc.get_mut("partner"),
            Owner::Specialist(i) => doc.get_mut("specialists").and_then(|a| a.get_mut(i)),
            Owner::Unbound => None,
        }
    }
    .and_then(|item| item.as_table_like_mut())
    .context("Team member no longer exists")?;
    if !person.contains_key("sessions") {
        person.insert("sessions", toml_edit::value(toml_edit::Array::new()));
    }
    let sessions = person
        .get_mut("sessions")
        .and_then(|v| v.as_array_mut())
        .context("Invalid session list in org profile")?;
    sessions.push(session);
    let output = doc.to_string();
    let next = Profile::parse(&output)?;
    lock.write_atomic(&output)
        .map_err(|_| anyhow!("Could not save org profile"))?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixtuoid_core::{AgentEvent, Reducer, Transport};
    use std::time::{Duration, SystemTime};

    #[allow(clippy::too_many_arguments)]
    fn bind_root(
        path: &Path,
        expected: &Profile,
        owner: Owner,
        id: AgentId,
        stamp: SystemTime,
        scene: &SceneState,
        aliases: &BTreeMap<String, String>,
        coverage: &Coverage,
        lineage: &Lineage,
    ) -> Result<Profile> {
        let write = prepare_link(
            path, expected, owner, id, stamp, scene, aliases, coverage, lineage,
        )?;
        std::thread::spawn(write).join().unwrap()
    }

    const PROFILE: &str = r#"
[lead]
name = "Lead Person"
role = "Lead"
[partner]
name = "Partner Person"
role = "Partner"
office_alias = "Atlas"
[[specialists]]
name = "Specialist"
role = "Research"
sessions = ["codex:explicit"]
office_alias = "Orbit"
"#;

    fn coverage() -> Coverage {
        Coverage::for_sources(&["codex".to_string()].into_iter().collect(), &[])
    }

    fn add(scene: &mut SceneState, id: &str, parent_id: Option<AgentId>, label: &str) -> AgentId {
        add_at(scene, id, parent_id, label, SystemTime::UNIX_EPOCH)
    }

    fn add_at(
        scene: &mut SceneState,
        id: &str,
        parent_id: Option<AgentId>,
        label: &str,
        at: SystemTime,
    ) -> AgentId {
        let agent_id = AgentId::from_parts("codex", id);
        Reducer::new().apply(
            scene,
            AgentEvent::SessionStart {
                agent_id,
                parent_id,
                session_id: id.to_string(),
                source: "codex".into(),
                cwd: "/secret/path".into(),
            },
            at,
            Transport::Hook,
        );
        scene.agents.get_mut(&agent_id).unwrap().label = label.into();
        agent_id
    }

    #[test]
    fn recovered_helper_is_not_a_root_even_when_seen_before_its_parent() {
        const CHILD: &str = "01234567-1234-1234-1234-000000000001";
        const PARENT: &str = "01234567-1234-1234-1234-000000000002";
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("org-chart.toml");
        let profile = PROFILE.replace("codex:explicit", &format!("codex:{PARENT}"));
        std::fs::write(&path, &profile).unwrap();
        let expected = Profile::load(&path).unwrap();
        let mut scene = SceneState::uniform(6);
        let child = add(&mut scene, CHILD, None, "Atlas");
        let offered = |lineage: &Lineage| {
            live_rows(None, &scene, &BTreeMap::new(), &coverage(), lineage)[0].linkable
        };
        assert!(!offered(&Lineage::new(d.path().into())));
        let root = d
            .path()
            .join(format!("rollout-2026-03-01T00-00-00-{CHILD}.jsonl"));
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":CHILD,"source":"cli"}});
        std::fs::write(&root, format!("{meta}\n")).unwrap();
        assert!(offered(&Lineage::from_paths(
            &scene,
            &coverage(),
            vec![root]
        )));
        let parent = add_at(
            &mut scene,
            PARENT,
            None,
            "None",
            SystemTime::UNIX_EPOCH + Duration::from_secs(1),
        );
        let aliases = [("cx·path".into(), "Atlas".into())].into_iter().collect();
        let rollout = d
            .path()
            .join(format!("rollout-2026-03-01T00-00-00-{CHILD}.jsonl"));
        let header = serde_json::json!({"type":"session_meta","payload":{"id":CHILD,"source":{"subagent":{"thread_spawn":{"parent_thread_id":PARENT}}}}});
        std::fs::write(&rollout, format!("{header}\n")).unwrap();
        let lineage = Lineage::from_paths(&scene, &coverage(), vec![rollout]);
        let status = |s: &SceneState| {
            live_rows(Some(&expected), s, &aliases, &coverage(), &lineage)
                .into_iter()
                .find(|row| row.id == child)
                .map(|r| (r.owner, r.depth, r.spawned))
        };
        assert_eq!(status(&scene), Some((Owner::Specialist(0), 1, true)));
        assert!(scene.agents[&child].parent_id.is_none());
        assert!(bind_root(
            &path,
            &expected,
            Owner::Lead,
            child,
            scene.agents[&child].created_at,
            &scene,
            &BTreeMap::new(),
            &coverage(),
            &lineage
        )
        .is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), profile);
        let hook_parent = add(&mut scene, "real-hook", None, "None");
        scene.agents.get_mut(&child).unwrap().parent_id = Some(hook_parent);
        assert_eq!(status(&scene), Some((Owner::Unbound, 1, true)));
        scene.agents.get_mut(&child).unwrap().parent_id = None;
        scene.agents.remove(&parent);
        add_at(
            &mut scene,
            PARENT,
            None,
            "None",
            SystemTime::UNIX_EPOCH + Duration::from_secs(2),
        );
        assert_eq!(status(&scene), Some((Owner::Unbound, 0, true)));
        scene.agents.remove(&child);
        add_at(
            &mut scene,
            CHILD,
            None,
            "Atlas",
            SystemTime::UNIX_EPOCH + Duration::from_secs(3),
        );
        assert_eq!(status(&scene), Some((Owner::Unbound, 0, false)));
    }

    #[test]
    fn profile_validates_ownership_and_never_echoes_private_source_text() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("chart");
        std::fs::write(&path, PROFILE).unwrap();
        assert_eq!(
            Profile::load(&path).unwrap().specialists[0].name,
            "Specialist"
        );
        for extra in [
            "\n[[specialists]]\nname='Duplicate'\nrole='different'\nsessions=['codex:explicit']",
            "\n[[specialists]]\nname='specIALIST'\nrole='different'",
            "\nprivate-bad='unclosed",
        ] {
            std::fs::write(&path, format!("{PROFILE}{extra}")).unwrap();
            let err = Profile::load(&path).unwrap_err().to_string();
            assert!(!err.contains("private-bad"));
            assert!(!err.contains("codex:explicit"));
        }
    }

    #[test]
    fn live_tree_uses_real_edges_generations_and_only_explicit_owner_evidence() {
        let p: Profile = toml::from_str(PROFILE).unwrap();
        let mut scene = SceneState::uniform(12);
        let root = add(&mut scene, "explicit", None, "Unknown");
        let helper = add(&mut scene, "private-id", Some(root), "/secret/path");
        add(&mut scene, "nested", Some(helper), "Orbit");
        let alias = add(&mut scene, "alias-root", None, "Atlas");
        let unbound = add(&mut scene, "roster-imposter", None, "Orbit");
        add(&mut scene, "not-an-alias", Some(unbound), "Atlas");
        let aliases = [
            ("cx·path".into(), "Atlas".into()),
            ("cx·other".into(), "Orbit".into()),
        ]
        .into_iter()
        .collect();
        let rows = live_rows(Some(&p), &scene, &aliases, &coverage(), &Lineage::default());
        let specialist = rows
            .iter()
            .filter(|r| r.owner == Owner::Specialist(0))
            .collect::<Vec<_>>();
        assert_eq!(
            specialist
                .iter()
                .map(|r| (r.depth, r.spawned))
                .collect::<Vec<_>>(),
            [(0, false), (1, true), (2, true)]
        );
        assert_eq!(rows.iter().filter(|r| r.owner == Owner::Partner).count(), 1);
        assert_eq!(rows.iter().filter(|r| r.owner == Owner::Unbound).count(), 2);
        assert!(rows
            .iter()
            .all(|r| !r.label.contains('/') && !r.label.contains("private-id")));
        scene.agents.get_mut(&alias).unwrap().exiting_at = Some(SystemTime::UNIX_EPOCH);
        scene.agents.get_mut(&root).unwrap().created_at += Duration::from_secs(1);
        let after = live_rows(Some(&p), &scene, &aliases, &coverage(), &Lineage::default());
        assert!(after.iter().all(|r| r.owner == Owner::Unbound));
        assert_eq!(
            after.len(),
            4,
            "live children stay visible, without a false owner"
        );
    }

    #[test]
    fn ambiguous_roots_cycles_and_hidden_sources_do_not_fabricate_ownership() {
        let p: Profile = toml::from_str(PROFILE).unwrap();
        let mut scene = SceneState::uniform(12);
        let a = add(&mut scene, "a", None, "Atlas");
        let b = add(&mut scene, "b", None, "Atlas");
        let aliases = [("cx·path".into(), "Atlas".into())].into_iter().collect();
        let rows = live_rows(Some(&p), &scene, &aliases, &coverage(), &Lineage::default());
        assert!(rows.iter().all(|r| r.owner == Owner::Unbound));
        scene.agents.get_mut(&a).unwrap().parent_id = Some(b);
        scene.agents.get_mut(&b).unwrap().parent_id = Some(a);
        let rows = live_rows(None, &scene, &aliases, &coverage(), &Lineage::default());
        assert!(rows.iter().all(|r| r.owner == Owner::Unbound));
        assert_eq!(rows.len(), 2);
        assert!(live_rows(
            Some(&p),
            &scene,
            &aliases,
            &Coverage::default(),
            &Lineage::default()
        )
        .is_empty());
    }

    #[test]
    fn stale_reused_parent_cannot_claim_children_and_an_explicit_nested_member_owns_its_helpers() {
        let p: Profile = toml::from_str(PROFILE).unwrap();
        let mut scene = SceneState::uniform(8);
        let outer = add(&mut scene, "outer", None, "Atlas");
        let member = add(&mut scene, "explicit", Some(outer), "Orbit");
        let child = add(&mut scene, "child", Some(member), "Orbit");
        let aliases = [("cx·path".into(), "Atlas".into())].into_iter().collect();
        let proj =
            |s: &SceneState| live_rows(Some(&p), s, &aliases, &coverage(), &Lineage::default());
        assert_eq!(
            proj(&scene)
                .iter()
                .find(|r| r.id == child)
                .map(|r| (r.owner, r.depth)),
            Some((Owner::Specialist(0), 1))
        );
        let recent = scene.agents[&member].created_at + Duration::from_secs(1);
        scene.agents.remove(&member);
        let mut reducer = Reducer::new();
        reducer.apply(
            &mut scene,
            AgentEvent::SessionStart {
                agent_id: member,
                parent_id: Some(outer),
                source: "codex".into(),
                session_id: "explicit".into(),
                cwd: "/secret/path".into(),
            },
            recent,
            Transport::Hook,
        );
        let after = proj(&scene);
        assert_eq!(
            after
                .iter()
                .find(|r| r.id == child)
                .map(|r| (r.owner, r.depth, r.spawned)),
            Some((Owner::Unbound, 0, true))
        );
    }

    #[test]
    fn aliases_never_bind_using_a_wrong_project_source_or_resident_key() {
        let p: Profile = toml::from_str(PROFILE).unwrap();
        let mut scene = SceneState::uniform(4);
        add(&mut scene, "root", None, "Atlas");
        for key in ["cx·elsewhere", "cc·path", "fixture", "Atlas"] {
            let aliases = [(key.into(), "Atlas".into())].into_iter().collect();
            assert_eq!(
                live_rows(Some(&p), &scene, &aliases, &coverage(), &Lineage::default())[0].owner,
                Owner::Unbound
            );
        }
        let aliases = [("cx·path".into(), "Atlas".into())].into_iter().collect();
        assert_eq!(
            live_rows(None, &scene, &aliases, &coverage(), &Lineage::default())[0].owner,
            Owner::Unbound
        );
    }

    #[test]
    fn vault_profile_follows_the_master_and_writes_only_local_links() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("team.md");
        let path = dir.path().join("org-chart.toml");
        let specialist = "## Builder\n<!-- office: specialist dev guest:2 -->\n**Role:** Engineering\n**Scope:** Tools\n| Actual workflow | Trigger | Output |\n| --- | --- | --- |\n| Ship | Check | Result |\n";
        let front = "## Lead\n<!-- office: lead boss -->\n**Role:** Direction\n**Scope:** Review\n## Peer\n<!-- office: partner peer -->\n**Role:** Partner\n**Scope:** Coordinate\n";
        let initial = format!("{front}{specialist}");
        let pointer = format!(
            "team_file = {}\n",
            toml::Value::String(md.to_string_lossy().into_owned())
        );
        std::fs::write(&path, &pointer).unwrap();
        std::fs::write(&md, &initial).unwrap();
        let p = Profile::load(&path).unwrap();
        assert_eq!(p.specialists[0].workflows, ["Ship"]);
        assert_eq!(p.specialists[0].avatar.as_deref(), Some("guest:2"));
        let mut scene = SceneState::uniform(4);
        let root = add(&mut scene, "local-root", None, "Other");
        let link = |p: &Profile| {
            bind_root(
                &path,
                p,
                Owner::Specialist(0),
                root,
                scene.agents[&root].created_at,
                &scene,
                &BTreeMap::new(),
                &coverage(),
                &Lineage::default(),
            )
        };
        let changed = initial.replace("Engineering", "New role");
        std::fs::write(&md, &changed).unwrap();
        assert!(link(&p).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), pointer);
        let updated = link(&Profile::load(&path).unwrap()).unwrap();
        assert_eq!(updated.specialists[0].sessions, ["codex:local-root"]);
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&md, front).unwrap();
        assert!(Profile::load(&path).is_err());
        assert!(link(&updated).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        std::fs::write(&md, &changed).unwrap();
        assert_eq!(Profile::load(&path).unwrap(), updated);
        assert_eq!(std::fs::read_to_string(&md).unwrap(), changed);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("Builder"));
        let extra = specialist
            .replace("dev ", "other ")
            .replace("Builder", "Extra");
        std::fs::write(
            &md,
            format!("{front}{extra}{}", specialist.replace("Builder", "Renamed")),
        )
        .unwrap();
        let reloaded = Profile::load(&path).unwrap();
        assert_eq!(reloaded.specialists[1].name, "Renamed");
        assert_eq!(reloaded.specialists[1].sessions, ["codex:local-root"]);
        assert!(reloaded.specialists[0].sessions.is_empty());
        for bad in [
            initial.replace("specialist dev", "specialist peer"),
            initial.replace("**Scope:** Tools", ""),
            initial.replace("## Builder", "## Lead"),
            initial.replace("office: lead", "office: unknown"),
        ] {
            std::fs::write(&md, bad).unwrap();
            assert!(Profile::load(&path).is_err());
        }
    }

    #[test]
    fn workspace_paths_are_not_persistent_session_identities() {
        let mut scene = SceneState::uniform(4);
        let root = add(&mut scene, "workspace", None, "Unit");
        let slot = scene.agents.get_mut(&root).unwrap();
        slot.session_id = slot.cwd.to_string_lossy().into_owned().into();
        let rows = live_rows(
            None,
            &scene,
            &BTreeMap::new(),
            &coverage(),
            &Lineage::default(),
        );
        assert!(!rows[0].linkable);
    }

    #[test]
    fn explicit_link_preserves_the_private_file_and_rechecks_selection_before_writing() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("org-chart.toml");
        let original = format!("# retained user note\n{PROFILE}");
        std::fs::write(&path, &original).unwrap();
        let expected = Profile::load(&path).unwrap();
        let mut scene = SceneState::uniform(6);
        let root = add(&mut scene, "new-choice", None, "Cedar");
        let child = add(&mut scene, "child", Some(root), "Orbit");
        let aliases = BTreeMap::new();
        let created = scene.agents[&root].created_at;
        let bind = |expected, who, id, g| {
            bind_root(
                &path,
                expected,
                who,
                id,
                g,
                &scene,
                &aliases,
                &coverage(),
                &Lineage::default(),
            )
        };
        assert!(bind(&expected, Owner::Partner, child, created).is_err());
        assert!(bind(
            &expected,
            Owner::Partner,
            root,
            created + Duration::from_secs(1)
        )
        .is_err());
        assert!(bind(&expected, Owner::Unbound, root, created).is_err());
        assert!(bind(&expected, Owner::Specialist(12), root, created).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::write(&path, original.replace("Partner Person", "Changed partner")).unwrap();
        assert!(bind(&expected, Owner::Partner, root, created).is_err());
        let changed = Profile::load(&path).unwrap();
        let new = bind(&changed, Owner::Specialist(0), root, created).unwrap();
        assert_eq!(
            new.specialists[0].sessions,
            ["codex:explicit", "codex:new-choice"]
        );
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .starts_with("# retained user note\n"));
        assert!(bind(&new, Owner::Partner, root, created).is_err());
        assert!(live_rows(
            Some(&new),
            &scene,
            &aliases,
            &coverage(),
            &Lineage::default()
        )
        .iter()
        .all(|r| r.owner == Owner::Specialist(0)));
    }
}
