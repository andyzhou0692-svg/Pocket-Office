use super::{Person, Profile};
use anyhow::{anyhow, ensure, Context, Result};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(untagged)]
enum Source {
    Vault(Pointer),
    Standalone(Box<Profile>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pointer {
    team_file: PathBuf,
    #[serde(default)]
    links: BTreeMap<String, Link>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(default)]
    sessions: Vec<String>,
    office_alias: Option<String>,
}

pub(super) fn resolve(text: &str) -> Result<Profile> {
    let source: Source = toml::from_str(text).map_err(|_| anyhow!("invalid org profile TOML"))?;
    let pointer = match source {
        Source::Vault(pointer) => pointer,
        Source::Standalone(p) => return Ok(*p),
    };
    let path = &pointer.team_file;
    ensure!(
        path.is_absolute()
            && path.extension().is_some_and(|ext| ext == "md")
            && path.symlink_metadata()?.is_file(),
        "Invalid team source"
    );
    let md = Profile::read_text(path)?;
    ensure!(
        md.len() as u64 <= Profile::MAX_BYTES,
        "Team record too large"
    );
    from_markdown(&md, pointer.links)
}

fn field<'a>(body: &'a str, label: &str) -> Result<&'a str> {
    let mut values = body
        .lines()
        .filter_map(|s| s.trim().strip_prefix(label))
        .map(str::trim);
    let value = values.next().context("Missing team field")?;
    ensure!(
        !value.is_empty() && values.next().is_none(),
        "Invalid team field"
    );
    Ok(value)
}

fn from_markdown(md: &str, mut links: BTreeMap<String, Link>) -> Result<Profile> {
    const TAG: &str = "<!-- office:";
    let mut seen = BTreeSet::new();
    let (mut lead, mut partner, mut specialists) = (None, None, Vec::new());
    // Only tagged second-level sections are people. Other notes and links are
    // neither interpreted as instructions nor followed outside this one file.
    let normalized = md.replace("\r\n", "\n");
    let sections = format!("\n{normalized}");
    for section in sections.split("\n## ").skip(1) {
        if !section.contains(TAG) {
            continue;
        }
        let (name, body) = section.split_once('\n').context("No member fields")?;
        let marker = field(body, TAG)?
            .strip_suffix("-->")
            .context("Incomplete member marker")?;
        let mut parts = marker.split_whitespace();
        let tier = parts.next().context("Missing relationship")?;
        let key = parts.next().context("Missing member ID")?;
        ensure!(
            key.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                && seen.insert(key),
            "Invalid or duplicate member ID"
        );
        let avatar = parts.next().map(str::to_owned);
        ensure!(parts.next().is_none(), "Invalid member marker");
        let link = links.remove(key).unwrap_or_default();
        let workflows = body
            .lines()
            .skip_while(|s| !s.trim_start().starts_with("| Actual workflow |"))
            .skip(2)
            .take_while(|s| s.trim_start().starts_with('|'))
            .filter_map(|s| s.split('|').nth(1))
            .map(|s| s.trim().to_owned())
            .collect();
        let person = Person {
            record_id: Some(key.to_owned()),
            name: name.trim().to_owned(),
            role: field(body, "**Role:**")?.trim_end_matches('.').to_owned(),
            scope: field(body, "**Scope:**")?.to_owned(),
            workflows,
            avatar,
            sessions: link.sessions,
            office_alias: link.office_alias,
        };
        match tier {
            "lead" if lead.is_none() => lead = Some(person),
            "partner" if partner.is_none() => partner = Some(person),
            "specialist" => specialists.push(person),
            _ => return Err(anyhow!("Invalid or duplicate relationship")),
        }
    }
    ensure!(
        seen.len() == md.matches(TAG).count(),
        "Orphan member marker"
    );
    ensure!(
        links.is_empty(),
        "A linked member is missing from the team record"
    );
    Ok(Profile {
        lead: lead.context("Missing team lead")?,
        partner: partner.context("Missing partner")?,
        specialists,
    })
}
