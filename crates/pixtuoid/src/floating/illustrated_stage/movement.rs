use super::{Action, Pt, Room, State};
use pixtuoid_core::AgentId;
use pixtuoid_scene::{
    layout::{Point, WaypointKind},
    motion::{octile_path_len, MotionState, WanderKind, WanderPhase},
};
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

pub(super) fn landmark(room: Room, kind: WaypointKind) -> Pt {
    use WaypointKind::*;
    let l = room.landmarks();
    match kind {
        Pantry | SnackShelf | VendingMachine | Island => l.pantry,
        Couch | MeetingSofa | MeetingStand => l.meeting,
        Printer => l.printer,
        PhoneBooth | StandingDesk => l.board,
    }
}

pub(super) fn amble(room: Room, dest: Point) -> Pt {
    // An engine aimless target has no named prop: map it onto the carpeted
    // cross-aisle, not into an illustrated desk or a wall.
    let stations = room.stations();
    let first = stations[0];
    let last = stations[stations.len() - 1];
    let steps = i32::from(dest.x % 101);
    Pt {
        x: first.left + (last.feet().x - first.left) * steps / 100,
        y: crosslane(room),
    }
}

pub(super) fn chair_approach(foot: Pt) -> Pt {
    const STEP_BELOW_CHAIR: i32 = 12;
    Pt {
        x: foot.x,
        y: foot.y + STEP_BELOW_CHAIR,
    }
}

pub(super) struct Leg {
    end: Pt,
    last: Pt,
    points: Vec<Pt>,
    travelled: f64,
    length: f64,
    observed: SystemTime,
}

// In the 1120px illustrated room a 160px adult travels roughly two thirds of
// their height per second. Terminal-grid progress alone can sprint an actor
// across a long painted aisle when the corresponding engine leg is short.
const STROLL_PX_PER_SECOND: f64 = 104.;

fn crosslane(room: Room) -> i32 {
    let stations = room.stations();
    if stations.len() > 1 {
        (stations[0].feet().y + stations[stations.len() - 1].top) / 2
    } else {
        chair_approach(stations[0].feet()).y
    }
}

// Every path first steps out of the chair. Its vertical leg is placed in a
// side aisle (never through the front/back row), then joins the common carpet.
fn to_cross(room: Room, p: Pt) -> Vec<Pt> {
    let stations = room.stations();
    let middle = crosslane(room);
    if room == Room::Vivian && p == room.landmarks().door {
        // Between the library and the bar, only this narrow strip of marble
        // connects the elevator to the gallery's central aisle.
        const LIBRARY_FRONT: i32 = 448;
        let aisle = room.landmarks().pantry.x;
        return vec![
            p,
            Pt {
                x: p.x,
                y: LIBRARY_FRONT,
            },
            Pt {
                x: aisle,
                y: LIBRARY_FRONT,
            },
            Pt {
                x: aisle,
                y: middle,
            },
        ];
    }
    let mut points = vec![p];
    let first = stations[0];
    let right = stations
        .iter()
        .map(|s| s.left + s.width as i32)
        .max()
        .unwrap_or(first.left);
    const EDGE_CLEARANCE: i32 = 16;
    let (exit, aisle) = if let Some(st) = stations.iter().find(|s| s.feet() == p) {
        (chair_approach(p), st.left - EDGE_CLEARANCE)
    } else if p.x < first.left || p.x > right || p.y == middle {
        (p, p.x)
    } else if p.y < first.top {
        let side = if p.x - first.left < right - p.x {
            first.left - EDGE_CLEARANCE
        } else {
            right + EDGE_CLEARANCE
        };
        (p, side)
    } else {
        let side = stations
            .iter()
            .map(|s| s.left - EDGE_CLEARANCE)
            .min_by_key(|x| (x - p.x).abs())
            .unwrap_or(first.left - EDGE_CLEARANCE);
        (p, side)
    };
    points.extend([
        exit,
        Pt {
            x: aisle,
            y: exit.y,
        },
        Pt {
            x: aisle,
            y: middle,
        },
    ]);
    points.dedup();
    points
}

fn path(room: Room, start: Pt, end: Pt) -> Vec<Pt> {
    if start == end {
        return vec![start];
    }
    let mut points = to_cross(room, start);
    points.extend(to_cross(room, end).into_iter().rev());
    points.dedup();
    points
}

/// Animals stroll between registered props and pause on arrival. The clock
/// animates only an already-present animal; it never establishes presence.
pub(super) const COMPANION_STROLL_MS: u64 = 12_000;
pub(super) const COMPANION_REST_MS: u64 = 8_000;
pub(super) fn companion_phase(elapsed: Duration) -> (u64, u64) {
    let half = COMPANION_STROLL_MS + COMPANION_REST_MS;
    let ms = elapsed.as_millis().min(u128::from(u64::MAX)) as u64;
    (ms / half, ms % half)
}

pub(super) fn companion(room: Room, start: Pt, end: Pt, elapsed: Duration) -> (Pt, bool, bool) {
    let (leg, into) = companion_phase(elapsed);
    let (a, b) = if leg.is_multiple_of(2) {
        (start, end)
    } else {
        (end, start)
    };
    let (at, heading) = position(
        &path(room, a, b),
        into.min(COMPANION_STROLL_MS) as f64 / COMPANION_STROLL_MS as f64,
    );
    (
        at,
        into < COMPANION_STROLL_MS,
        matches!(heading, Action::Walk { left: true, .. }),
    )
}

fn distance(a: Pt, b: Pt) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

fn length(points: &[Pt]) -> f64 {
    f64::from(points.windows(2).map(|v| distance(v[0], v[1])).sum::<i32>())
}

fn position(points: &[Pt], t: f64) -> (Pt, Action) {
    at_distance(points, t.clamp(0., 1.) * length(points))
}

fn at_distance(points: &[Pt], mut d: f64) -> (Pt, Action) {
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = f64::from(distance(a, b));
        if n > 0. && d <= n {
            let f = d / n;
            return (
                Pt {
                    x: a.x + (f64::from(b.x - a.x) * f).round() as i32,
                    y: a.y + (f64::from(b.y - a.y) * f).round() as i32,
                },
                Action::Walk {
                    left: b.x < a.x,
                    back: b.y < a.y,
                },
            );
        }
        d -= n;
    }
    (*points.last().expect("a leg has endpoints"), Action::Stand)
}

impl Leg {
    pub(super) fn resume_at(&mut self, now: SystemTime) {
        // Slow repaints or a hidden window must not spend seconds of accumulated
        // walking time in one visible frame. Exits keep their hard deadline.
        const MAX_ANIMATION_STEP: Duration = Duration::from_millis(300);
        if let Some(minimum) = now.checked_sub(MAX_ANIMATION_STEP) {
            self.hold_through(minimum);
        }
    }

    pub(super) fn hold_through(&mut self, until: SystemTime) {
        self.observed = self.observed.max(until);
    }

    fn new(points: Vec<Pt>, observed: SystemTime) -> Self {
        Self {
            last: points[0],
            end: points[points.len() - 1],
            travelled: 0.,
            length: length(&points),
            observed,
            points,
        }
    }

    fn advance(&mut self, fraction: f64, now: SystemTime, exiting: bool) -> (Pt, Action) {
        let dt = now.duration_since(self.observed).unwrap_or_default();
        self.observed = self.observed.max(now);
        let desired = (fraction.clamp(0., 1.) * self.length).max(self.travelled);
        // A session exit has a hard reducer deadline: preserve the engine's
        // compressed departure so we reach the door before the slot vanishes.
        self.travelled = if exiting {
            desired
        } else {
            desired.min(self.travelled + dt.as_secs_f64() * STROLL_PX_PER_SECOND)
        };
        let (at, action) = at_distance(&self.points, self.travelled);
        self.last = at;
        (at, action)
    }

    fn redirect(&self, room: Room, target: Pt) -> Self {
        // If interrupted on the way out, retrace the actual visible aisle back
        // to the chair. A fresh route from a mid-segment point can cut a corner.
        let points = if let Some(i) = self.points.iter().position(|&p| p == target) {
            let target_distance = length(&self.points[..=i]);
            let backwards = target_distance < self.travelled;
            let lo = target_distance.min(self.travelled);
            let hi = target_distance.max(self.travelled);
            let mut waypoints = Vec::new();
            let mut offset = 0.;
            for pair in self.points.windows(2) {
                offset += f64::from(distance(pair[0], pair[1]));
                if lo < offset && offset < hi {
                    waypoints.push(pair[1]);
                }
            }
            if backwards {
                waypoints.reverse();
            }
            let mut points = vec![self.last];
            points.extend(waypoints);
            points.push(target);
            points.dedup();
            points
        } else {
            path(room, self.last, target)
        };
        Self::new(points, self.observed)
    }
}

// The engine exports segment-local t after applying A*. Recover progress on
// that frozen polyline with *its own* distance metric; using segment-local t
// across an illustrated path would restart every time the route turned.
fn progress(motion: Option<&MotionState>, from: Point, to: Point, t: u16) -> f64 {
    let frac = f64::from(t) / 1000.;
    if let Some(frozen) = motion.and_then(|m| m.walk_path.as_ref()) {
        let pts = &frozen.path;
        if let Some(i) = pts.windows(2).position(|s| s == [from, to]) {
            let total = octile_path_len(pts);
            if total > 0 {
                return (f64::from(octile_path_len(&pts[..=i]))
                    + frac * f64::from(octile_path_len(&[from, to])))
                    / f64::from(total);
            }
        }
    }
    frac
}

#[allow(clippy::too_many_arguments)]
pub(super) fn walk(
    routes: &mut HashMap<AgentId, Leg>,
    id: AgentId,
    room: Room,
    home: Pt,
    venue_spot: Option<Pt>,
    previous: Option<Pt>,
    state: State,
    motion: Option<&MotionState>,
    from: Point,
    to: Point,
    t: u16,
    now: SystemTime,
) -> (Pt, Action) {
    let door = room.landmarks().door;
    let dest = motion
        .map(|m| match m.wander.target.kind {
            WanderKind::Named { kind, .. } => venue_spot.unwrap_or_else(|| landmark(room, kind)),
            WanderKind::Aimless => amble(room, m.wander.target.dest),
        })
        .unwrap_or(home);
    let (start, end) = if state == State::Exiting {
        (home, door)
    } else if motion.is_some_and(|m| m.snap_back.is_some()) {
        (dest, home)
    } else {
        match motion.map(|m| m.wander.phase) {
            Some(WanderPhase::WalkingOut) => (home, dest),
            Some(WanderPhase::WalkingBack) => (dest, home),
            _ => (door, home),
        }
    };
    let leg = routes
        .entry(id)
        .or_insert_with(|| Leg::new(path(room, previous.unwrap_or(start), end), now));
    if leg.end != end {
        *leg = leg.redirect(room, end);
    }
    leg.advance(progress(motion, from, to, t), now, state == State::Exiting)
}

pub(super) fn settle(
    routes: &mut HashMap<AgentId, Leg>,
    id: AgentId,
    room: Room,
    previous: Option<Pt>,
    destination: (Pt, Action),
    now: SystemTime,
) -> (Pt, Action) {
    if let Some(start) = previous.filter(|&at| at != destination.0) {
        routes
            .entry(id)
            .or_insert_with(|| Leg::new(path(room, start, destination.0), now));
    }
    let Some(leg) = routes.get_mut(&id) else {
        return destination;
    };
    if leg.end != destination.0 {
        *leg = leg.redirect(room, destination.0);
    }
    let walking = leg.advance(1., now, false);
    if leg.travelled < leg.length {
        return walking;
    }
    routes.remove(&id);
    destination
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_break_retraces_only_the_visible_walk_and_finishes_without_a_snap() {
        let room = Room::Trading;
        let home = room.stations()[0].feet();
        let start = SystemTime::UNIX_EPOCH;
        let mut out = Leg::new(path(room, home, room.landmarks().printer), start);
        let elapsed = Duration::from_secs(2);
        let halfway = out.advance(1., start + elapsed, false).0;
        let mut back = out.redirect(room, home);
        assert_eq!(back.last, halfway);
        assert!((back.length - out.travelled).abs() <= 1.);
        let id = AgentId::from_parts("codex", "interrupted");
        let mut routes = HashMap::new();
        let turn = start + elapsed;
        assert_eq!(
            back.advance(1., turn - Duration::from_secs(1), false).0,
            halfway
        );
        assert_eq!(back.advance(1., turn, false).0, halfway);
        routes.insert(id, back);
        let halfway_back = settle(
            &mut routes,
            id,
            room,
            None,
            (home, Action::Work),
            turn + elapsed / 2,
        );
        assert!(matches!(halfway_back.1, Action::Walk { .. }));
        assert_eq!(
            halfway_back.0,
            at_distance(&out.points, out.travelled / 2.).0
        );
        let at_desk = settle(
            &mut routes,
            id,
            room,
            None,
            (home, Action::Work),
            turn + elapsed,
        );
        assert_eq!(at_desk, (home, Action::Work));
        assert!(!routes.contains_key(&id));
    }

    #[test]
    fn actual_paths_pass_on_the_carpet_and_finish_at_the_seat() {
        for room in [Room::Trading, Room::Standard, Room::Vivian] {
            for station in room.stations() {
                for arrive in [
                    room.landmarks().door,
                    room.landmarks().meeting,
                    room.landmarks().pantry,
                    room.landmarks().board,
                    room.landmarks().printer,
                    amble(room, Point { x: 53, y: 27 }),
                ] {
                    let points = path(room, arrive, station.feet());
                    assert_eq!(position(&points, 0.).0, arrive);
                    assert_eq!(position(&points, 1.).0, station.feet());
                    for step in 0..=100 {
                        let (p, _) = position(&points, f64::from(step) / 100.);
                        if room == Room::Vivian {
                            assert!(
                                !(p.x > 228 && p.x < 793 && p.y > 502 && p.y < 645),
                                "{p:?} crossed the executive board table"
                            );
                            assert!(
                                !(p.x > 946 && p.y > 458 && p.y < 604),
                                "{p:?} crossed the executive bar"
                            );
                        }
                        for obstacle in room.stations() {
                            assert!(
                                !(p.x > obstacle.left
                                    && p.x < obstacle.left + obstacle.width as i32
                                    && p.y > obstacle.top
                                    && p.y < obstacle.feet().y),
                                "{p:?} entered {obstacle:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
