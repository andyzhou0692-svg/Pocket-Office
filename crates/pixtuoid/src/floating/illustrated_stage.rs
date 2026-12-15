//! One view over the ordinary reducer and its existing ambient cast. A page has
//! its own engine session because local desk zero on another page is another chair.
use super::illustrated_cast::{canonical, Look};
use super::illustrated_room::{Pt, Room};
use crate::runtime::VisualCoworkers;
use pixtuoid_core::sprite::format::Pack;
use pixtuoid_core::state::{ActivityState, DaemonState, GlobalDeskIndex};
use pixtuoid_core::{AgentId, SceneState};
use pixtuoid_scene::floor::{
    display_floor_count, display_floor_role, num_floors, project_display_floor_scene,
    DisplayFloorRole, FloorMeta, FloorSession,
};
use pixtuoid_scene::motion::{MotionState, WanderKind, WanderPhase};
use pixtuoid_scene::pet::{Pet, PetKind};
use pixtuoid_scene::{pose::Pose, theme::Theme};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, SystemTime};

mod corgi;
pub(super) use corgi::CorgiPose;
mod desk_chat;
mod looks;
mod movement;
#[cfg(test)]
mod tests;
mod venue_chat;

// Quiet rooms are capped even when every desk belongs to a real session.
const IDLE_PER_PAGE: usize = 7;
// The illustrated room is usually watched from the corner of the screen.
const READING_TIME: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Active,
    Waiting,
    Idle,
    Exiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Work,
    Sit,
    Stand,
    Walk { left: bool, back: bool },
    Pet { left: bool, elapsed_ms: u64 },
    Sleep,
    Coffee,
}

pub(super) struct Actor {
    pub id: AgentId,
    pub look: Look,
    pub label: String,
    pub desk: usize,
    pub at: Pt,
    pub action: Action,
    pub state: State,
    pub resident: bool,
    pub speech: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StagePetKind {
    Cat,
    Dog,
    Lobster,
}
impl StagePetKind {
    pub(super) fn resident(room: Room) -> (Self, PetKind) {
        match room {
            Room::Vivian => (Self::Cat, PetKind::Cat),
            Room::Trading | Room::Standard => (Self::Dog, PetKind::Dog),
        }
    }
}
pub(super) struct StagePet {
    pub kind: StagePetKind,
    pub name: String,
    pub at: Pt,
    pub moving: bool,
    pub left: bool,
    pub corgi: CorgiPose,
    pub action_ms: u64,
}

pub(super) struct StageFrame {
    pub role: DisplayFloorRole,
    pub trading_event: pixtuoid_scene::pixel_painter::TradingEventPhase,
    pub floor: usize,
    pub floors: usize,
    pub page: usize,
    pub pages: usize,
    pub actors: Vec<Actor>,
    pub pets: Vec<StagePet>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Floor {
    Trading,
    Standard(usize),
    Executive,
}
impl From<DisplayFloorRole> for Floor {
    fn from(role: DisplayFloorRole) -> Self {
        match role {
            DisplayFloorRole::Trading => Self::Trading,
            DisplayFloorRole::Standard { operational_floor } => Self::Standard(operational_floor),
            DisplayFloorRole::Vivian => Self::Executive,
        }
    }
}
fn room(role: DisplayFloorRole) -> Room {
    match role {
        DisplayFloorRole::Trading => Room::Trading,
        DisplayFloorRole::Standard { .. } => Room::Standard,
        DisplayFloorRole::Vivian => Room::Vivian,
    }
}
type Key = (Floor, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Nav {
    Up,
    Down,
    PrevRoom,
    NextRoom,
}

impl Nav {
    pub(super) fn is_floor(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }
}

#[derive(Default)]
struct PageEngine {
    sim: FloorSession,
    corgi: corgi::Corgi,
    desk_chat: desk_chat::DeskChat,
    venue_lines: Vec<venue_chat::Line>,
    routes: HashMap<AgentId, movement::Leg>,
    // Preserve each visitor's position from walk-out through return; a new arrival
    // must not push a speaker sideways in the middle of a line.
    visits: HashMap<AgentId, (Pt, Pt)>,
}

fn destination(room: Room, motion: &MotionState) -> Option<Pt> {
    match motion.wander.target.kind {
        WanderKind::Named { kind, .. } if motion.wander.phase != WanderPhase::Seated => {
            Some(movement::landmark(room, kind))
        }
        _ => None,
    }
}

fn visiting_spot(room: Room, base: Pt, occupied: &HashMap<AgentId, (Pt, Pt)>) -> Pt {
    // One shoulder-width of clearance, also in the angled second row of a group.
    const SHOULDERS: i32 = 60;
    const ANKLES: i32 = 14;
    let can_stand = |p: Pt| {
        let (w, h) = super::illustrated_room::CANVAS;
        (SHOULDERS / 2..w as i32 - SHOULDERS / 2).contains(&p.x)
            && (room.landmarks().door.y.min(base.y)..h as i32 - ANKLES).contains(&p.y)
            && !room.stations().iter().any(|s| {
                (s.left - ANKLES..s.left + s.width as i32 + ANKLES).contains(&p.x)
                    && (s.top..s.feet().y + ANKLES).contains(&p.y)
            })
            && !occupied
                .values()
                .any(|(_, q)| (p.x - q.x).pow(2) + (p.y - q.y).pow(2) < SHOULDERS.pow(2))
    };
    if !occupied.values().any(|(_, spot)| *spot == base) {
        return base;
    }
    // Most painted break fixtures stand against a side wall; put the next
    // guest toward the open carpet, not on the counter behind this stop.
    let inward = if base.x < super::illustrated_room::CANVAS.0 as i32 / 2 {
        1
    } else {
        -1
    };
    for ring in 1..=room.stations().len() as i32 {
        for (dx, dy) in [
            (inward, 0),
            (inward, 1),
            (0, 1),
            (inward, -1),
            (0, -1),
            (-inward, 0),
            (-inward, 1),
            (-inward, -1),
        ] {
            let spot = Pt {
                x: base.x + dx * SHOULDERS * ring,
                y: base.y + dy * SHOULDERS * ring,
            };
            if can_stand(spot) {
                return spot;
            }
        }
    }
    base
}

pub(super) struct Stage {
    cast: VisualCoworkers,
    looks: looks::Looks,
    opened_at: Option<SystemTime>,
    pack: Pack,
    pets: Vec<Pet>,
    engines: BTreeMap<Key, PageEngine>,
    views: Vec<(Key, usize)>,
    current: Key,
}

impl Stage {
    pub(super) fn new(names: BTreeMap<String, String>, pets: Vec<Pet>, pack: Pack) -> Self {
        Self {
            cast: VisualCoworkers::new(names),
            looks: Default::default(),
            opened_at: None,
            pack,
            pets,
            views: Vec::new(),
            engines: BTreeMap::new(),
            current: (Floor::Trading, 0),
        }
    }

    pub(super) fn navigate(&mut self, nav: Nav) -> Option<(usize, usize)> {
        let i = self.views.iter().position(|&(k, _)| k == self.current)?;
        let floor = self.views[i].1;
        let first_on = |level| self.views.iter().position(|&(_, f)| f == level);
        let to = match nav {
            Nav::Up => first_on(floor + 1)?,
            Nav::Down => first_on(floor.checked_sub(1)?)?,
            Nav::NextRoom => self
                .views
                .get(i + 1)
                .filter(|(_, f)| *f == floor)
                .map(|_| i + 1)?,
            Nav::PrevRoom => i.checked_sub(1).filter(|&n| self.views[n].1 == floor)?,
        };
        self.current = self.views[to].0;
        Some((floor, self.views[to].1))
    }

    pub(super) fn frame(&mut self, raw: &SceneState, now: SystemTime, theme: &Theme) -> StageFrame {
        let opened = *self.opened_at.get_or_insert(now);
        let already_here = opened
            .checked_sub(Duration::from_millis(
                pixtuoid_scene::pose::ENTRY_ANIMATION_MS,
            ))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let mut full = self.cast.render_paged_scene(raw, now);
        // Ambient stand-ins cover absent people, not second shifts of a live
        // session. Compare canonical roster names, not exact titles or lineage.
        let present: HashSet<_> = full
            .agents
            .values()
            .filter(|s| raw.is_live_generation(s.agent_id, s.created_at))
            .filter_map(|s| canonical(&s.label))
            .collect();
        full.agents.retain(|id, s| {
            raw.agents.contains_key(id)
                || !canonical(&s.label).is_some_and(|name| present.contains(name))
        });
        for (&id, display) in &mut full.agents {
            if !raw.is_live_generation(id, display.created_at) {
                // A resident was already in the building when the view opened:
                // skip only the engine's arrival, then begin its normal desk dwell.
                // Equal event and creation times avoid inventing prior work.
                display.state = ActivityState::Idle;
                display.created_at = already_here;
                display.last_event_at = already_here;
                display.state_started_at = opened;
            }
        }
        // The canonical floor projector reserves "Vivian" for one executive.
        // A real child or second root can independently have that display
        // name: keep its label, but don't let the projector drop its slot.
        let is_vivian = |name: &str| {
            name.split_whitespace()
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("vivian"))
        };
        let executive = full
            .agents
            .values()
            .filter(|s| s.parent_id.is_none() && canonical(&s.label) == Some("Vivian"))
            .max_by_key(|s| {
                (
                    raw.is_live_generation(s.agent_id, s.created_at),
                    s.last_event_at,
                    s.agent_id,
                )
            })
            .map(|s| s.agent_id);
        let mut retained_names = HashMap::new();
        for (&id, slot) in &mut full.agents {
            if is_vivian(&slot.label) && Some(id) != executive {
                retained_names.insert(id, std::mem::replace(&mut slot.label, "".into()));
            }
        }
        let nf = display_floor_count(&full);
        let ops = num_floors(&full);
        let mut pages = BTreeMap::new();
        for floor in 0..nf {
            let role = display_floor_role(floor, ops);
            let n = room(role).stations().len();
            let projected = project_display_floor_scene(&full, role);
            let mut slots: Vec<_> = projected.agents.values().collect();
            slots.sort_by_key(|a| {
                (
                    !raw.agents.contains_key(&a.agent_id),
                    a.desk_index.0,
                    a.agent_id,
                )
            });
            let mut idle_by_chunk = HashMap::<usize, usize>::new();
            let mut here = BTreeMap::new();
            for slot in slots {
                let seat = slot.desk_index.0;
                let chunk = seat / n;
                // Each desk chunk owns adjacent overflow pages. Moving its
                // eighth idle to the next page never steals another desk, and
                // working, waiting and departing coworkers keep their homes.
                let idle = matches!(slot.state, ActivityState::Idle) && slot.exiting_at.is_none();
                let subpage = if idle {
                    let ordinal = idle_by_chunk.entry(chunk).or_default();
                    let subpage = *ordinal / IDLE_PER_PAGE;
                    *ordinal += 1;
                    subpage
                } else {
                    0
                };
                let page = here
                    .entry(chunk * n.div_ceil(IDLE_PER_PAGE) + subpage)
                    .or_insert_with(|| SceneState::uniform(n));
                let mut placed = slot.clone();
                if let Some(label) = retained_names.get(&slot.agent_id) {
                    placed.label = label.clone();
                }
                placed.desk_index = GlobalDeskIndex(seat % n);
                placed.floor_idx = 0;
                page.agents.insert(placed.agent_id, placed);
            }
            if here.is_empty() {
                here.insert(0, SceneState::uniform(n));
            }
            let count = here.len();
            for (index, (chunk, scene)) in here.into_iter().enumerate() {
                pages.insert(
                    (Floor::from(role), chunk),
                    (floor, role, index, count, scene),
                );
            }
        }
        self.looks.observe(
            pages.iter().flat_map(|(&key, p)| {
                p.4.agents.values().map(move |s| {
                    (
                        key,
                        s.agent_id,
                        s.label.as_ref(),
                        raw.is_live_generation(s.agent_id, s.created_at),
                    )
                })
            }),
            executive,
        );
        self.views = pages.iter().map(|(&key, p)| (key, p.0)).collect();
        if !pages.contains_key(&self.current) {
            // A collapsed overflow's desks return to the preceding room on
            // this floor, not necessarily its first room.
            let floor = self.current.0;
            self.current = pages
                .range((floor, 0)..=self.current)
                .next_back()
                .or_else(|| pages.range(self.current..=(floor, usize::MAX)).next())
                .map_or(self.views[0].0, |(&key, _)| key);
        }
        self.engines.retain(|k, _| pages.contains_key(k));
        let (floor, role, page, count, scene) = &pages[&self.current];
        let room = room(*role);
        let meta = FloorMeta::for_display_floor(*floor, ops);
        let mut pets = self.pets_on_floor(room, &full, *floor, *page, now);
        let engine = self.engines.entry(self.current).or_default();
        engine.routes.retain(|id, _| scene.agents.contains_key(id));
        // Camera-independent simulation viewport with enough ordinary office
        // geometry for eight stations, even in a thumbnail-sized native window.
        const ENGINE_SIZE: (u16, u16) = (240, 160);
        // The terminal's trading and executive backdrops have no break destinations.
        // Use regular office routes for their painted pantry, meeting area and printer.
        let sim_meta = match role {
            DisplayFloorRole::Standard { .. } => meta,
            DisplayFloorRole::Trading | DisplayFloorRole::Vivian => FloorMeta {
                floor_seed: FloorMeta::for_floor(*floor, nf).floor_seed,
                ..meta
            },
        };
        let sim =
            engine
                .sim
                .observe_with_theme(scene, &self.pack, ENGINE_SIZE, sim_meta, now, theme);
        let mut actors = Vec::new();
        if let Some(sim) = sim {
            let motions = &engine.sim.floor.ctx.motion;
            engine.visits.retain(|id, (base, _)| {
                scene.agents.contains_key(id)
                    && motions.get(id).and_then(|m| destination(room, m)) == Some(*base)
            });
            for slot in &sim.agents {
                let id = slot.agent_id;
                let desk = slot.desk_index.0;
                let home = room.stations()[desk].feet();
                let pose = sim.poses.get(&id).copied().flatten();
                if pose.is_none() && slot.exiting_at.is_some() {
                    continue;
                }
                let resident = !raw
                    .agents
                    .get(&id)
                    .is_some_and(|s| raw.is_live_generation(id, s.created_at));
                let state = if slot.exiting_at.is_some() {
                    State::Exiting
                } else if resident {
                    State::Idle
                } else {
                    match slot.state {
                        ActivityState::Active { .. } => State::Active,
                        ActivityState::Waiting { .. } => State::Waiting,
                        ActivityState::Idle => State::Idle,
                    }
                };
                if state == State::Idle {
                    if let (Some(leg), Some(until)) =
                        (engine.routes.get_mut(&id), engine.corgi.held_until(id, now))
                    {
                        leg.hold_through(until);
                    }
                }
                let resolved = sim
                    .characters
                    .iter()
                    .find(|p| sim.agents[p.agent_idx].agent_id == id);
                let motion = motions.get(&id);
                let venue_spot = motion.and_then(|m| destination(room, m)).map(|base| {
                    if let Some((_, spot)) = engine.visits.get(&id) {
                        *spot
                    } else {
                        let spot = visiting_spot(room, base, &engine.visits);
                        engine.visits.insert(id, (base, spot));
                        spot
                    }
                });
                let (at, action) = if let Some(Pose::Walking {
                    from, to, t_x1000, ..
                }) = pose
                {
                    movement::walk(
                        &mut engine.routes,
                        id,
                        room,
                        home,
                        venue_spot,
                        state,
                        motion,
                        from,
                        to,
                        t_x1000,
                        now,
                    )
                } else {
                    let destination = match pose {
                        Some(Pose::AtWaypoint { kind, .. }) => (
                            venue_spot.unwrap_or_else(|| movement::landmark(room, kind)),
                            if kind == pixtuoid_scene::layout::WaypointKind::Pantry {
                                Action::Coffee
                            } else {
                                Action::Stand
                            },
                        ),
                        Some(Pose::AimlessAt { dest }) => {
                            (movement::amble(room, dest), Action::Stand)
                        }
                        _ if state == State::Waiting => (home, Action::Sit),
                        _ if state == State::Active => (home, Action::Work),
                        _ if resolved.is_some_and(|p| p.anim_name == "holding_coffee") => {
                            (home, Action::Coffee)
                        }
                        _ if resolved
                            .is_some_and(|p| p.anim_name.starts_with("seated_sleeping")) =>
                        {
                            (home, Action::Sleep)
                        }
                        Some(Pose::StandingAtDesk) => {
                            (movement::chair_approach(home), Action::Stand)
                        }
                        _ => (home, Action::Sit),
                    };
                    movement::settle(&mut engine.routes, id, room, destination, now)
                };
                actors.push(Actor {
                    id,
                    look: self
                        .looks
                        .get(id)
                        .unwrap_or_else(|| Look::from(slot.label.as_ref())),
                    label: slot.label.to_string(),
                    desk,
                    at,
                    action,
                    state,
                    resident,
                    speech: resolved.and_then(|p| p.speech),
                });
            }
        }
        engine.retain_conversations_in_earshot(&mut actors, now);
        engine.desk_chat.update(&mut actors, room, now, theme);
        if let Some(dog) = pets.iter_mut().find(|p| p.kind == StagePetKind::Dog) {
            engine.corgi.encounter(
                dog,
                &mut actors,
                now,
                corgi::page_seed(*floor, self.current.1),
            );
        }
        actors.sort_by_key(|a| (a.at.y, a.id));
        StageFrame {
            role: *role,
            trading_event: if *role == DisplayFloorRole::Trading && *page == 0 {
                pixtuoid_scene::pixel_painter::trading_event_phase(now)
            } else {
                pixtuoid_scene::pixel_painter::TradingEventPhase::Inactive
            },
            floor: *floor,
            floors: nf,
            page: *page,
            pages: *count,
            actors,
            pets,
        }
    }

    fn pets_on_floor(
        &self,
        room: Room,
        full: &SceneState,
        floor: usize,
        page: usize,
        now: SystemTime,
    ) -> Vec<StagePet> {
        let mut result = Vec::new();
        let (kind, species) = StagePetKind::resident(room);
        if let Some(pet) = self.pets.iter().find(|p| p.kind == species) {
            let marks = room.landmarks();
            let elapsed = now
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default();
            let elapsed = if kind == StagePetKind::Dog {
                self.engines
                    .get(&self.current)
                    .map_or(elapsed, |e| e.corgi.clock(now))
            } else {
                elapsed
            };
            let (at, moving, left) =
                movement::companion(room, marks.meeting, marks.printer, elapsed);
            let (corgi, action_ms) = if kind == StagePetKind::Dog {
                corgi::Corgi::action(elapsed, corgi::page_seed(floor, self.current.1))
            } else {
                (CorgiPose::Normal, 0)
            };
            result.push(StagePet {
                kind,
                name: pet.name.clone(),
                at,
                moving,
                left,
                corgi,
                action_ms,
            });
        }
        if let Some(presence) = full
            .daemons()
            .get(pixtuoid_core::source::openclaw::SOURCE_NAME)
            .filter(|p| floor == 0 && page == 0 && p.display_state() != DaemonState::Down)
        {
            let marks = room.landmarks();
            let elapsed = now.duration_since(presence.entered_at).unwrap_or_default();
            let (at, moving, left) = movement::companion(room, marks.door, marks.printer, elapsed);
            result.push(StagePet {
                kind: StagePetKind::Lobster,
                name: "OpenClaw".into(),
                at,
                moving,
                left,
                corgi: CorgiPose::Normal,
                action_ms: 0,
            });
        }
        result
    }
}
