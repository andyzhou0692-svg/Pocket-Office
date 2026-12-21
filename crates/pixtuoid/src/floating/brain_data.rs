//! Reads only the local documents explicitly named by the user's guide manifest.
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

// A local manifest describes a compact reference; sources can include a substantial append-only log.
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_SOURCE: usize = 4 * 1024 * 1024;
const MAX_SECTIONS: usize = 24;
const EXCERPT_LINES: usize = 48;
const LINE_CHARS: usize = 640;
const RECENT: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Guide {
    pub(super) sections: Vec<Section>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Section {
    pub(super) title: String,
    pub(super) lines: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    regular: bool,
    length: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
fn stamp(path: &Path) -> Option<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| Stamp {
        regular: m.is_file(),
        length: m.len(),
        modified: m.modified().ok(),
        #[cfg(unix)]
        identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
    })
}

pub(super) struct SourceGuide {
    path: PathBuf,
    watched: BTreeMap<PathBuf, Option<Stamp>>,
    current: Guide,
}
impl SourceGuide {
    pub(super) fn new(config: &Path) -> Self {
        let mut result = Self {
            path: config.into(),
            watched: BTreeMap::new(),
            current: Guide::default(),
        };
        result.refresh();
        result
    }
    pub(super) fn guide(&self) -> &Guide {
        &self.current
    }
    pub(super) fn refresh(&mut self) -> bool {
        if !self.watched.is_empty() && self.watched.iter().all(|(p, old)| stamp(p) == *old) {
            return false;
        }
        // Take stamps before reading; atomic replacement during a read forces another refresh.
        self.watched.clear();
        self.watched.insert(self.path.clone(), stamp(&self.path));
        let updated = load_guide(&self.path, &mut self.watched).unwrap_or_else(|message| Guide {
            sections: vec![Section {
                title: "Brain guide".into(),
                lines: vec![message.into()],
            }],
        });
        let changed = self.current != updated;
        self.current = updated;
        changed
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    section: Vec<SourceSection>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceSection {
    title: String,
    file: PathBuf,
    intro: Option<String>,
    heading: Option<String>,
    #[serde(default)]
    kind: Kind,
}
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    #[default]
    Markdown,
    StartupMetrics,
    RecentChanges,
}

fn read_text(path: &Path, limit: usize) -> Result<String, &'static str> {
    let unavailable = "Source unavailable: local file missing or unreadable.";
    // FIFOs and devices aren't documents. Nonblocking open also covers replacement
    // of a previously regular file by a FIFO between the metadata check and open.
    if !fs::metadata(path).map_err(|_| unavailable)?.is_file() {
        return Err("Source unavailable: not a regular file.");
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    let file = opts.open(path).map_err(|_| unavailable)?;
    let meta = file.metadata().map_err(|_| unavailable)?;
    if !meta.is_file() {
        return Err("Source unavailable: not a regular file.");
    }
    const LARGE: &str = "Source too large for the guide.";
    if meta.len() > limit as u64 {
        return Err(LARGE);
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| unavailable)?;
    if buf.len() > limit {
        return Err(LARGE);
    }
    String::from_utf8(buf).map_err(|_| "Source unavailable: expected UTF-8 text.")
}

fn load_guide(
    path: &Path,
    watched: &mut BTreeMap<PathBuf, Option<Stamp>>,
) -> Result<Guide, &'static str> {
    if matches!(path.try_exists(), Ok(false)) {
        return Err("To add a guide, place second-brain.toml beside config.toml.");
    }
    let contents = read_text(path, MAX_MANIFEST)
        .map_err(|_| "Guide configuration unavailable. Check the local manifest.")?;
    let manifest: Manifest = toml::from_str(&contents)
        .map_err(|_| "Invalid guide configuration. Check the local manifest.")?;
    if manifest.section.is_empty() || manifest.section.len() > MAX_SECTIONS {
        return Err("Invalid section count in guide configuration.");
    }
    let mut cache = BTreeMap::new();
    let mut guide = Guide::default();
    for entry in manifest.section {
        let title = plain(&entry.title);
        if title.is_empty() || entry.file.as_os_str().is_empty() {
            return Err("A guide section is missing its title or source file.");
        }
        let source = path.parent().unwrap_or(Path::new(".")).join(entry.file);
        let mut lines = Vec::new();
        if let Some(intro) = entry.intro {
            let line = plain(&intro);
            if !line.is_empty() {
                lines.push(line);
            }
        }
        let record = cache.entry(source.clone()).or_insert_with(|| {
            watched.insert(source.clone(), stamp(&source));
            read_text(&source, MAX_SOURCE)
        });
        let rendered = record
            .as_deref()
            .map_err(|err| *err)
            .and_then(|text| match entry.kind {
                Kind::Markdown => excerpt(text, entry.heading.as_deref()),
                Kind::StartupMetrics => metrics(text),
                Kind::RecentChanges => changes(text),
            });
        match rendered {
            Ok(body) => lines.extend(body),
            Err(msg) => lines.push(msg.into()),
        }
        guide.sections.push(Section { title, lines });
    }
    Ok(guide)
}

fn heading(text: &str) -> Option<(usize, &str)> {
    let n = text.bytes().take_while(|&b| b == b'#').count();
    ((1..=6).contains(&n) && text.as_bytes().get(n).is_some_and(u8::is_ascii_whitespace))
        .then(|| (n, text[n..].trim().trim_end_matches('#').trim_end()))
}

fn excerpt(text: &str, target: Option<&str>) -> Result<Vec<String>, &'static str> {
    let mut selected = target.is_none();
    let mut level = None;
    let mut front = false;
    let mut fence: Option<(char, usize, bool)> = None;
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if i == 0 && line == "---" {
            front = true;
            continue;
        }
        if front {
            if matches!(line, "---" | "...") {
                front = false;
            }
            continue;
        }
        let marker = line
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))
            .map(|c| (c, line.chars().take_while(|&v| v == c).count()));
        if let Some((f, n, literal)) = fence {
            if marker.is_some_and(|(c, k)| c == f && k >= n && line[k..].trim().is_empty()) {
                fence = None;
            } else if selected
                && literal
                && !line.is_empty()
                && !push_excerpt(&mut lines, clip(&crate::strip_control_chars(raw)))
            {
                break;
            }
            continue;
        }
        if let Some((c, n)) = marker.filter(|(_, n)| *n >= 3) {
            fence = Some((c, n, matches!(line[n..].trim(), "" | "text" | "plaintext")));
            continue;
        }
        let mut body = line;
        if let Some((n, name)) = heading(line) {
            if level.is_some_and(|anchor| n <= anchor) {
                break;
            }
            if !selected && target.is_some_and(|want| want.trim() == name) {
                selected = true;
                level = Some(n);
                continue;
            }
            body = name;
        }
        if !selected
            || body.is_empty()
            || body.starts_with("<!--")
            || body.starts_with("[!")
            || body.chars().all(|c| "|:-= *".contains(c))
        {
            continue;
        }
        let clean = plain(body);
        if clean.is_empty() {
            continue;
        }
        if !push_excerpt(&mut lines, clean) {
            break;
        }
    }
    if !selected {
        return Err("Heading not found in the current source.");
    }
    if lines.is_empty() {
        return Err("No readable text in this section.");
    }
    Ok(lines)
}

fn push_excerpt(lines: &mut Vec<String>, line: String) -> bool {
    if lines.len() == EXCERPT_LINES {
        lines.push("Excerpt ends here; the source contains more.".into());
        return false;
    }
    lines.push(line);
    true
}

// Keep the visible link label, not Markdown URL targets. Rendering is plain text:
// nothing in a guide entry can run an instruction, open a link or execute source code.
fn plain(text: &str) -> String {
    let raw = crate::strip_control_chars(&text.replace(['\r', '\n', '\t'], " "));
    let mut rest = raw.as_str();
    let mut display = String::new();
    while let Some((label, target)) = rest.split_once("](") {
        if let Some((before, name)) = label.rsplit_once('[') {
            display.push_str(before.trim_end_matches('!'));
            display.push_str(name);
            let mut depth = 1usize;
            let end = target.char_indices().find_map(|(i, ch)| {
                match ch {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(i + 1)
            });
            rest = end.map_or("", |i| &target[i..]);
        } else {
            display.push_str(label);
            display.push_str("](");
            rest = target;
        }
    }
    display.push_str(rest);
    let display = display.replace("**", "").replace("__", "").replace('`', "");
    let display = display.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&display)
}

fn clip(text: &str) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(LINE_CHARS).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[derive(Deserialize)]
struct Counts {
    before: Sample,
    after: Sample,
}
#[derive(Deserialize)]
struct Sample {
    characters: u64,
    exit_code: Option<i64>,
}
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d as char);
    }
    out
}
fn metrics(text: &str) -> Result<Vec<String>, &'static str> {
    let data: Counts = serde_json::from_str(text)
        .map_err(|_| "Measurement unavailable: expected before and after character counts.")?;
    if [data.before.exit_code, data.after.exit_code]
        .into_iter()
        .flatten()
        .any(|c| c != 0)
    {
        return Err("Measurement unavailable: a recorded run did not succeed.");
    }
    let (before, after) = (data.before.characters, data.after.characters);
    let direction = match before.cmp(&after) {
        std::cmp::Ordering::Equal => "no change",
        std::cmp::Ordering::Greater => "fewer",
        std::cmp::Ordering::Less => "more",
    };
    let change = if before == 0 {
        "No percentage: the baseline was zero.".into()
    } else if before == after {
        "No change in output size.".into()
    } else {
        format!(
            "{:.1}% {direction} characters.",
            (before.abs_diff(after) as f64 / before as f64) * 100.
        )
    };
    Ok(vec![
        format!("Before: {} characters.", grouped(before)),
        format!("After: {} characters.", grouped(after)),
        change,
        "This measures recorded hook output, not total tokens, cost, speed or answer quality."
            .into(),
    ])
}

fn changes(text: &str) -> Result<Vec<String>, &'static str> {
    let mut rows = text.lines();
    let header: Vec<_> = rows.next().unwrap_or_default().split('\t').collect();
    let col = |key| {
        header
            .iter()
            .position(|&name| name == key)
            .ok_or("Change log unavailable: required columns are missing.")
    };
    let (date, area, change) = (col("date")?, col("area")?, col("change")?);
    let mut out = Vec::new();
    for row in rows.rev().filter(|row| !row.trim().is_empty()).take(RECENT) {
        let cells: Vec<_> = row.split('\t').collect();
        let value = |i: usize| {
            cells
                .get(i)
                .map(|s| plain(s))
                .filter(|s| !s.is_empty())
                .ok_or("A recent change-log entry is incomplete.")
        };
        out.push(format!("{} · {}", value(date)?, value(area)?));
        out.push(value(change)?);
    }
    if out.is_empty() {
        return Err("No change-log entries recorded.");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn section(title: &str, source: &str, kind: &str) -> String {
        format!("[[section]]\ntitle={title:?}\nfile={source:?}\nkind={kind:?}\n")
    }
    fn body(reader: &SourceGuide, section: usize) -> String {
        reader.guide().sections[section].lines.join("\n")
    }

    #[test]
    fn local_markdown_reads_just_the_heading_and_replaces_stale_content() {
        let dir = tempdir().unwrap();
        let manifest = dir.path().join("guide.toml");
        let doc = dir.path().join("manual.md");
        fs::write(
            &manifest,
            section("Operating guide", "manual.md", "markdown")
                + "heading='Rules'\nintro='Current rules'\n",
        )
        .unwrap();
        let source = "# Before\nunselected\n```md\n## Rules\nfiction\n```\n## Rules\nRead **[the record](https://private.invalid/thing(foo))** first.\n### Scope\nNested point\n## After\nnot selected";
        fs::write(&doc, source).unwrap();
        let mut reader = SourceGuide::new(&manifest);
        let content = body(&reader, 0);
        for yes in ["Current rules", "Read the record first.", "Nested point"] {
            assert!(content.contains(yes), "{content}");
        }
        for no in ["unselected", "fiction", "private.invalid", "not selected"] {
            assert!(!content.contains(no), "{content}");
        }
        assert!(!reader.refresh());
        fs::write(&doc, source.replace("Nested point", "Edited point")).unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("Edited point"));
        fs::write(&doc, "## Other\nold information").unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("Heading not found"));
        fs::remove_file(&doc).unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("Source unavailable"));
        fs::remove_file(&manifest).unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("second-brain.toml"));
        assert!(!body(&reader, 0).contains("Current rules"));
    }

    #[test]
    fn metric_uses_measured_characters_not_claimed_percentage() {
        let dir = tempdir().unwrap();
        let manifest = dir.path().join("guide.toml");
        fs::write(
            &manifest,
            section("Saved trial • 2024-01-01", "counts.json", "startup_metrics"),
        )
        .unwrap();
        let file = dir.path().join("counts.json");
        fs::write(
            &file,
            r#"{"before":{"characters":12000},"after":{"characters":900},"reduction_percent":11}"#,
        )
        .unwrap();
        let mut reader = SourceGuide::new(&manifest);
        let text = body(&reader, 0);
        for yes in ["12,000", "900", "92.5%", "characters"] {
            assert!(text.contains(yes), "{text}");
        }
        assert!(!text.contains("11%"));
        fs::write(
            &file,
            r#"{"before":{"characters":0},"after":{"characters":7}}"#,
        )
        .unwrap();
        assert!(reader.refresh());
        assert!(!body(&reader, 0).contains('%'));
        assert!(body(&reader, 0).contains("baseline"));
    }

    #[test]
    fn current_log_columns_respect_privacy_and_newest_is_first() {
        let dir = tempdir().unwrap();
        let manifest = dir.path().join("guide.toml");
        fs::write(&manifest, section("Updates", "log.tsv", "recent_changes")).unwrap();
        let log = dir.path().join("log.tsv");
        fs::write(&log,"date\tarea\tchange\tfiles\twhy\tstatus\n2020-01-02\tCore\tOld change\tPRIVATE FILE\tPRIVATE WHY\tactive\n2020-01-03\tReader\tNew change\tPRIVATE FILE\tPRIVATE WHY\tactive\n").unwrap();
        let mut reader = SourceGuide::new(&manifest);
        let text = body(&reader, 0);
        assert!(text.find("New change").unwrap() < text.find("Old change").unwrap());
        assert!(text.contains("2020-01-03"));
        assert!(!text.contains("PRIVATE"));
        fs::write(&log, "garbage header\nignore me").unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("column"));
    }

    #[test]
    fn selected_plain_text_tree_is_visible_while_fenced_headings_are_not_section_boundaries() {
        let source = "## Storage\n```\nrecords/    ← current knowledge\n  note.md   — supporting detail\n## Pretend heading\n```\n```sh\nDO_NOT_RENDER\n```\n## Real boundary\nsecret";
        let result = excerpt(source, Some("Storage")).unwrap().join("\n");
        assert!(
            result.contains("records/")
                && result.contains("note.md")
                && result.contains("Pretend heading")
        );
        assert!(!result.contains("DO_NOT_RENDER") && !result.contains("secret"));
    }

    #[test]
    fn hot_manifest_recovers_errors_without_ever_inserting_raw_source_in_diagnostics() {
        let dir = tempdir().unwrap();
        let manifest = dir.path().join("guide.toml");
        let mut reader = SourceGuide::new(&manifest);
        assert!(!reader.guide().sections.is_empty());
        fs::write(&manifest, "[[secret-malformed-nonsense").unwrap();
        assert!(reader.refresh());
        assert!(!body(&reader, 0).contains("secret-malformed"));
        fs::write(&manifest, section("Docs", "missing.md", "markdown")).unwrap();
        assert!(reader.refresh());
        fs::write(dir.path().join("missing.md"), "One\u{202e} line").unwrap();
        assert!(reader.refresh());
        assert_eq!(body(&reader, 0), "One line");
        fs::write(dir.path().join("missing.md"), vec![b'x'; MAX_SOURCE + 1]).unwrap();
        assert!(reader.refresh());
        assert!(body(&reader, 0).contains("too large"));
    }
}
