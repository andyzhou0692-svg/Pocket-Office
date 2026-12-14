use super::{Action, Pt, Room, State};
use pixtuoid_core::AgentId;
use pixtuoid_scene::{
    layout::{Point, WaypointKind},
    motion::{octile_path_len, MotionState, WanderKind, WanderPhase},
};
use std::collections::HashMap;
use std::time::Duration;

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trip {
    Entry,
    Exit,
    Away,
    Return,
}
pub(super) struct Leg {
    trip: Trip,
    end: Pt,
    last: Pt,
    points: Vec<Pt>,
}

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
    let mut points = to_cross(room, start);
    points.extend(to_cross(room, end).into_iter().rev());
    points.dedup();
    points
}

/// Animals stroll between registered props and pause on arrival. The clock
/// animates only an already-present animal; it never establishes presence.
pub(super) fn companion(room: Room, start: Pt, end: Pt, elapsed: Duration) -> (Pt, bool, bool) {
    const STROLL: Duration = Duration::from_secs(12);
    const REST: Duration = Duration::from_secs(8);
    let half = (STROLL + REST).as_millis();
    let ms = elapsed.as_millis();
    let (a, b) = if (ms / half).is_multiple_of(2) {
        (start, end)
    } else {
        (end, start)
    };
    let into = ms % half;
    let (at, heading) = position(
        &path(room, a, b),
        into.min(STROLL.as_millis()) as f64 / STROLL.as_millis() as f64,
    );
    (
        at,
        into < STROLL.as_millis(),
        matches!(heading, Action::Walk { left: true, .. }),
    )
}

fn position(points: &[Pt], t: f64) -> (Pt, Action) {
    let len = |a: Pt, b: Pt| (a.x - b.x).abs() + (a.y - b.y).abs();
    let mut d =
        t.clamp(0., 1.) * f64::from(points.windows(2).map(|v| len(v[0], v[1])).sum::<i32>());
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = f64::from(len(a, b));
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
    state: State,
    motion: Option<&MotionState>,
    from: Point,
    to: Point,
    t: u16,
) -> (Pt, Action) {
    let door = room.landmarks().door;
    let dest = motion
        .map(|m| match m.wander.target.kind {
            WanderKind::Named { kind, .. } => venue_spot.unwrap_or_else(|| landmark(room, kind)),
            WanderKind::Aimless => amble(room, m.wander.target.dest),
        })
        .unwrap_or(home);
    let (trip, start, end) = if state == State::Exiting {
        (Trip::Exit, home, door)
    } else if motion.is_some_and(|m| m.snap_back.is_some()) {
        (Trip::Return, dest, home)
    } else {
        match motion.map(|m| m.wander.phase) {
            Some(WanderPhase::WalkingOut) => (Trip::Away, home, dest),
            Some(WanderPhase::WalkingBack) => (Trip::Return, dest, home),
            _ => (Trip::Entry, door, home),
        }
    };
    if routes
        .get(&id)
        .is_none_or(|l| l.trip != trip || l.end != end)
    {
        let start = routes.get(&id).map_or(start, |l| l.last);
        routes.insert(
            id,
            Leg {
                trip,
                end,
                last: start,
                points: path(room, start, end),
            },
        );
    }
    let leg = routes
        .get_mut(&id)
        .expect("the illustrated walk was just registered");
    let (foot, pose) = position(&leg.points, progress(motion, from, to, t));
    leg.last = foot;
    (foot, pose)
}

#[cfg(test)]
mod tests {
    use super::*;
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
