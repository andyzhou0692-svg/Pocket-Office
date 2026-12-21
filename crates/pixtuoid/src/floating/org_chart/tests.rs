use super::*;

#[test]
fn explicitly_linked_member_keeps_their_portrait_despite_random_stage_name() {
    let mut p = fixture();
    p.partner.sessions.push("codex:private-link".into());
    p.partner.avatar = Some("guest:7".into());
    let rows = [live(Owner::Partner, "Partner", 0)];
    assert_eq!(
        portrait(&p.partner, 1, &rows, &|_| Some(Look::Guest(4))),
        Some(Look::Guest(7))
    );
}
#[test]
fn chart_summary_counts_work_before_links_without_counting_helpers_as_unassigned_roots() {
    let mut parent = live(Owner::Unbound, "An office session", 0);
    parent.status = "Waiting";
    let child = live(Owner::Unbound, "Helper", 1);
    let summary = activity_summary(&[parent, child], true);
    assert_eq!(summary, "1 working  ·  1 waiting  ·  1 unlinked");
    assert_eq!(activity_summary(&[], true), "No live sessions");
    assert_eq!(activity_summary(&[], false), "Tracking incomplete");
    assert!(
        activity_summary(&[live(Owner::Partner, "worker", 0)], false)
            .contains("Tracking incomplete")
    );
}

#[test]
fn actual_delegations_branch_beside_the_parent_on_desktop() {
    let rows = [
        live(Owner::Partner, "Root", 0),
        live(Owner::Partner, "First", 1),
        live(Owner::Partner, "Nested", 2),
        live(Owner::Partner, "Second", 1),
        live(Owner::Unbound, "Other", 0),
    ];
    let layout = branch_nodes(&rows, Rect::new(10, 40, 1000, 0));
    assert_eq!(layout.len(), rows.len());
    assert_eq!(layout[1].parent, Some(0));
    assert_eq!(layout[2].parent, Some(1));
    assert_eq!(layout[3].parent, Some(0));
    assert_eq!(layout[4].parent, None);
    assert!(layout[3].rect.y > layout[2].rect.y);
    assert_eq!(layout[3].rect.x, layout[1].rect.x);
    assert!(layout[2].rect.x > layout[1].rect.x);
    assert!(layout[4].rect.y > layout[3].rect.y);
    for width in [220, 350, 1000] {
        let chain: Vec<_> = (0..32).map(|i| live(Owner::Partner, "bot", i)).collect();
        let nodes = branch_nodes(&chain, Rect::new(0, 0, width, 0));
        for (i, node) in nodes.iter().enumerate() {
            let r = node.rect;
            assert!(r.x >= 0 && r.x + r.w <= width);
            assert!(nodes[..i]
                .iter()
                .all(|prior| prior.rect.y + prior.rect.h <= r.y
                    || prior.rect.x + prior.rect.w <= r.x));
        }
    }
}

#[test]
fn connected_overview_does_not_collapse_to_a_directory() {
    let mut p = fixture();
    p.specialists.push(p.specialists[0].clone());
    p.specialists.push(p.specialists[1].clone());
    for (size, scale, columns) in [
        ((2842, 2226), 2., 5),
        ((840, 990), 1., 3),
        ((390, 1040), 1., 2),
    ] {
        let mut chart = Chart::default();
        chart.render(Some(&p), &[], size, scale, |_| None);
        let cards: Vec<Rect> = chart
            .hits
            .iter()
            .filter_map(|(r, h)| matches!(h, Hit::Member(_)).then_some(*r))
            .collect();
        assert_eq!(cards.len(), 7);
        assert_eq!(cards[0].y, cards[1].y);
        assert!(cards[0].x + cards[0].w < cards[1].x);
        assert_eq!(cards.iter().filter(|r| r.y == cards[2].y).count(), columns);
        assert!(cards
            .iter()
            .all(|r| r.x >= 0 && r.x + r.w <= (f64::from(size.0) / scale) as i32));
    }
}

#[test]
fn helper_does_not_hide_work_or_waiting_from_its_parent_card() {
    let p = fixture();
    let mut root = live(Owner::Partner, "Root", 0);
    let mut child = live(Owner::Partner, "Helper", 1);
    root.status = "Idle";
    child.status = "Idle";
    let card = |a: &LiveRow, b: &LiveRow| {
        let mut chart = Chart::default();
        let image = chart.render(Some(&p), &[a.clone(), b.clone()], (1024, 768), 1., |_| None);
        let (r, _) = chart
            .hits
            .iter()
            .find(|(_, hit)| *hit == Hit::Member(1))
            .unwrap();
        image::imageops::crop_imm(&image, r.x as u32, r.y as u32, r.w as u32, r.h as u32).to_image()
    };
    let idle = card(&root, &child);
    child.status = "Working";
    let delegated = card(&root, &child);
    assert!(idle != delegated, "active helper must change owner status");
    root.status = "Waiting";
    assert!(
        delegated != card(&root, &child),
        "waiting takes precedence over working"
    );
}

fn fixture() -> Profile {
    toml::from_str(
        r#"
        [lead]
        name="Owner"
        role="Sets objectives"
        scope="Judgment"
        workflows=["Approve decisions"]
        [partner]
        name="Partner"
        avatar="guest:4"
        role="Working partner"
        scope="Everyday collaboration and coordination"
        workflows=["Review briefs", "Prepare meetings"]
        [[specialists]]
        name="Ana"
        role="Planning specialist"
        scope="Planning"
        workflows=["Prepare a forecast"]
        [[specialists]]
        name="Kai"
        role="Research specialist"
        scope="Research"
        workflows=["Trace sources"]
        [[specialists]]
        name="Rae"
        role="Operations specialist"
        scope="Operations"
        workflows=["Check schedules"]
    "#,
    )
    .unwrap()
}

#[test]
fn card_hit_targets_open_correct_detail_at_physical_scale_and_back_returns_to_chart() {
    let profile = fixture();
    let mut chart = Chart::default();
    let _ = chart.render(Some(&profile), &[], (1700, 1100), 2., |_| None);
    let (r, _) = *chart
        .hits
        .iter()
        .find(|(_, h)| *h == Hit::Member(1))
        .unwrap();
    assert!(chart.click(
        f64::from(r.x + r.w / 2) * 2.,
        f64::from(r.y + r.h / 2) * 2.,
        Some(&profile)
    ));
    assert_eq!(chart.detail, Some(1));
    assert!(chart.key(KeyCode::Esc, Some(&profile)));
    assert_eq!(chart.detail, None);
    assert!(!chart.key(KeyCode::Esc, Some(&profile)));
}

#[test]
fn compact_scroll_reaches_every_specialist_and_stays_below_the_header() {
    let profile = fixture();
    let mut chart = Chart::default();
    let size = (348, 270);
    let _ = chart.render(Some(&profile), &[], size, 1., |_| None);
    assert!(!chart.hits.iter().any(|(_, h)| *h == Hit::Member(4)));
    chart.scroll(i32::MAX);
    let _ = chart.render(Some(&profile), &[], size, 1., |_| None);
    assert!(chart.hits.iter().any(|(_, h)| *h == Hit::Member(4)));
    assert!(chart
        .hits
        .iter()
        .filter(|(_, h)| matches!(h, Hit::Member(_)))
        .all(|(r, _)| r.y >= BODY_TOP));
}

fn live(owner: Owner, label: &str, depth: usize) -> LiveRow {
    LiveRow {
        owner,
        id: AgentId::from_parts("codex", label),
        generation: SystemTime::UNIX_EPOCH,
        status: "Working",
        spawned: depth > 0,
        linkable: owner == Owner::Unbound && depth == 0,
        depth,
        label: label.into(),
    }
}

#[test]
fn desktop_centers_five_peers_on_one_branch_above_observed_delegations() {
    let mut p = fixture();
    for (name, role, wardrobe) in [
        ("Echo", "Editing specialist", "guest:7"),
        ("Atlas", "Logistics specialist", "guest:3"),
    ] {
        let mut member = p.specialists[0].clone();
        member.name = name.into();
        member.role = role.into();
        member.avatar = Some(wardrobe.into());
        p.specialists.push(member);
    }
    let rows = [
        live(Owner::Specialist(4), "Linked session", 0),
        live(Owner::Specialist(4), "Research bot", 1),
        live(Owner::Specialist(4), "Review bot", 2),
    ];
    let mut chart = Chart::default();
    let image = chart.render(Some(&p), &rows, (1200, 764), 1., |_| None);
    let cards: Vec<_> = chart
        .hits
        .iter()
        .filter_map(|(r, hit)| matches!(hit, Hit::Member(_)).then_some(*r))
        .collect();
    assert_eq!(cards.len(), 7);
    assert_eq!(cards[0].y, cards[1].y);
    assert!(cards[0].y + cards[0].h < cards[2].y);
    assert_eq!(cards[2].y, cards[3].y);
    assert_eq!(cards[3].y, cards[4].y);
    assert_eq!(cards[4].y, cards[5].y);
    assert_eq!(cards[5].y, cards[6].y);
    assert!((cards[2].x + cards[6].x + cards[6].w - 1200).abs() <= 1);
    assert_eq!(
        chart.limit, 0,
        "the nested delegation should still fit at office size"
    );
    if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
        image
            .save(std::path::Path::new(&dir).join("org-five.png"))
            .unwrap();
    }
    let last = cards[6];
    chart.click(f64::from(last.x + 1), f64::from(last.y + 1), Some(&p));
    assert_eq!(chart.detail, Some(6));
    chart.key(KeyCode::Esc, Some(&p));
    chart.render(Some(&p), &rows, (800, 380), 1., |_| None);
    assert!(chart.limit > 0);
    chart.key(KeyCode::End, Some(&p));
    chart.render(Some(&p), &rows, (800, 380), 1., |_| None);
    assert!(chart.hits.iter().any(|(_, hit)| *hit == Hit::Member(6)));
}
#[test]
fn explicit_link_picker_never_binds_a_delegate_or_replacement_after_refresh() {
    let p = fixture();
    let (root, bot) = (
        live(Owner::Unbound, "Office session", 0),
        live(Owner::Unbound, "Assistant", 1),
    );
    let mut chart = Chart::default();
    chart.select(Some(1));
    chart.render(Some(&p), &[root.clone(), bot], (580, 410), 1., |_| None);
    assert_eq!(chart.candidates, [(root.id, root.generation)]);
    chart.key(KeyCode::Char('l'), Some(&p));
    let mut newer = root.clone();
    newer.generation += std::time::Duration::from_secs(1);
    chart.render(
        Some(&p),
        std::slice::from_ref(&newer),
        (580, 410),
        1.,
        |_| None,
    );
    chart.key(KeyCode::Enter, Some(&p));
    assert!(
        chart.take_link().is_none(),
        "do not silently reassign highlight to a new incarnation"
    );
    chart.key(KeyCode::Down, Some(&p));
    chart.key(KeyCode::Enter, Some(&p));
    assert_eq!(
        chart.take_link(),
        Some((Owner::Partner, newer.id, newer.generation))
    );
    assert!(chart.take_link().is_none());
}

#[test]
fn a_slow_save_never_confirms_on_another_members_card() {
    let mut chart = Chart::default();
    chart.select(Some(1));
    chart.saving = Some(Owner::Partner);
    chart.select(Some(2));
    chart.link_result(true);
    assert!(chart.saving.is_none());
    assert_eq!(chart.result, None);
    chart.saving = Some(Owner::Specialist(0));
    chart.link_result(true);
    assert_eq!(chart.result, Some(true));
}

#[test]
fn duplicate_office_names_use_distinct_stable_tags_but_never_expose_session_ids() {
    let one = live(Owner::Unbound, "Office session", 0);
    let mut pending = one.clone();
    pending.linkable = false;
    let mut picker = Chart::default();
    picker.render(None, &[pending], (720, 480), 1., |_| None);
    assert!(picker.candidates.is_empty());
    let mut two = one.clone();
    two.id = AgentId::from_parts("codex", "private-second-session");
    let other = live(Owner::Unbound, "Different name", 0);
    let tags = picker_tags(&[one.clone(), two.clone(), other.clone()]);
    assert_ne!(tags[&one.id], tags[&two.id]);
    assert!(!tags.contains_key(&other.id));
    assert!(tags
        .values()
        .all(|s| s.len() >= 4 && s.bytes().all(|c| c.is_ascii_hexdigit())));
    assert_eq!(tags, picker_tags(&[other, two, one]));
}

#[test]
fn actual_office_art_and_only_observed_helpers_appear_in_overview_and_detail() {
    let p = fixture();
    let rows = [
        live(Owner::Partner, "Office session", 0),
        live(Owner::Partner, "Research bot", 1),
        live(Owner::Partner, "Review bot", 2),
        live(Owner::Unbound, "Other office session", 0),
    ];
    let mut chart = Chart::default();
    let size = (1024, 725);
    let render =
        |chart: &mut Chart, rows: &[LiveRow], sz| chart.render(Some(&p), rows, sz, 1., |_| None);
    let empty = render(&mut chart, &[], size);
    let filled = render(&mut chart, &rows, size);
    let (r, _) = *chart
        .hits
        .iter()
        .find(|(_, h)| *h == Hit::Member(1))
        .unwrap();
    assert_ne!(
        image::imageops::crop_imm(&empty, r.x as u32, r.y as u32, r.w as u32, r.h as u32)
            .to_image(),
        image::imageops::crop_imm(&filled, r.x as u32, r.y as u32, r.w as u32, r.h as u32)
            .to_image()
    );
    let expected = portrait(&p.partner, 1, &rows, &|_| Some(Look::Guest(4)));
    assert_eq!(
        expected,
        Some(Look::Guest(4)),
        "prefer the linked root's actual office appearance"
    );
    chart.select(Some(1));
    let detail = render(&mut chart, &rows, size);
    chart.select(None);
    let compact = render(&mut chart, &rows, (390, 540));
    if let Some(dir) = std::env::var_os("POCKET_OFFICE_ART_PROOF_DIR") {
        for (name, frame) in [
            ("org-overview", filled),
            ("org-empty", empty),
            ("org-member", detail),
            ("org-compact", compact),
        ] {
            frame
                .save(std::path::Path::new(&dir).join(format!("{name}.png")))
                .unwrap();
        }
    }
}
