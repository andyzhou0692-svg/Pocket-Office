use std::time::SystemTime;

use pixtuoid_core::sprite::{Rgb, RgbBuffer};

use crate::layout::Point;

const CYCLE_MS: u64 = 300_000;
// Two turns of desk chatter can both finish while the box is still out.
const EVENT_MS: u64 = 45_000;
const SET_OUT_MS: u64 = 5_000;
const FIRST_HELPINGS_MS: u64 = 20_000;
const SECONDS_MS: u64 = 29_000;
const LAST_SLICES_MS: u64 = 38_000;

/// Shared lunch clock. The historical variant names remain public for compatibility;
/// they are timing markers, not instructions to move or introduce any actors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TradingEventPhase {
    Inactive,
    Gathering,
    /// Fraction of the first-helpings interval that has elapsed.
    Flight(f32),
    Impact,
    Bow,
    Dispersal,
}

pub fn trading_event_phase(now: SystemTime) -> TradingEventPhase {
    let elapsed = super::epoch_ms(now) % CYCLE_MS;
    match elapsed {
        t if t >= EVENT_MS => TradingEventPhase::Inactive,
        t if t < SET_OUT_MS => TradingEventPhase::Gathering,
        t if t < FIRST_HELPINGS_MS => TradingEventPhase::Flight(
            (t - SET_OUT_MS) as f32 / (FIRST_HELPINGS_MS - SET_OUT_MS) as f32,
        ),
        t if t < SECONDS_MS => TradingEventPhase::Impact,
        t if t < LAST_SLICES_MS => TradingEventPhase::Bow,
        _ => TradingEventPhase::Dispersal,
    }
}

// At half-block scale the pale upright lid, red corners and amber pie are
// each larger silhouettes than the topping marks. Empty cells preserve the counter.
const BOX: [&[u8; 11]; 8] = [
    b".rwwwwwwwr.",
    b".wcccccccw.",
    b".wcccRcccw.",
    b".kwkkkkkwk.",
    b"wcCCCckcckw",
    b"wkCrCkcCCkw",
    b"wkkCkkkCkkw",
    b".rwwwwwwwr.",
];

pub(super) fn paint_trading_lunch(buf: &mut RgbBuffer, pos: Point, now: SystemTime) {
    use TradingEventPhase as Phase;
    let left = match trading_event_phase(now) {
        Phase::Inactive => return,
        Phase::Gathering | Phase::Flight(_) => 9,
        Phase::Impact => 7,
        Phase::Bow => 5,
        Phase::Dispersal => 4,
    };
    let x0 = i32::from(pos.x) - BOX[0].len() as i32 / 2;
    // The box's foot rests on the serving lip of the existing 14×18 sideboard.
    let y0 = i32::from(pos.y) - 3;
    for (y, row) in BOX.iter().enumerate() {
        for (x, &pixel) in row.iter().enumerate() {
            let chip = if (4..=6).contains(&y) && (left..9).contains(&x) {
                b'k'
            } else {
                pixel
            };
            let (r, g, b) = match chip {
                b'r' | b'R' => (162, 56, 39),
                b'w' => (247, 226, 186),
                b'k' => (151, 116, 82),
                b'c' if y < 3 => (223, 200, 158),
                b'c' => (181, 100, 43),
                b'C' => (251, 185, 73),
                _ => continue,
            };
            let (px, py) = (x0 + x as i32, y0 + y as i32);
            if (0..i32::from(buf.width())).contains(&px)
                && (0..i32::from(buf.height())).contains(&py)
            {
                buf.put(px as u16, py as u16, Rgb { r, g, b });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(ms: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_millis(ms)
    }

    #[test]
    fn lunch_stays_for_a_conversation_at_realistic_wallclock() {
        const WALL_CYCLE: u64 = 1_700_000_000_000 / CYCLE_MS * CYCLE_MS;
        let phase = |elapsed| trading_event_phase(at(WALL_CYCLE + elapsed));
        assert_eq!(phase(EVENT_MS - 1), TradingEventPhase::Dispersal);
        assert_eq!(phase(EVENT_MS), TradingEventPhase::Inactive);
    }

    #[test]
    fn pizza_lunch_lasts_for_a_conversation_then_leaves_the_counter_clear() {
        assert_eq!(trading_event_phase(at(0)), TradingEventPhase::Gathering);
        assert_eq!(
            trading_event_phase(at(SET_OUT_MS)),
            TradingEventPhase::Flight(0.)
        );
        assert_eq!(
            trading_event_phase(at(FIRST_HELPINGS_MS)),
            TradingEventPhase::Impact
        );
        assert_eq!(trading_event_phase(at(SECONDS_MS)), TradingEventPhase::Bow);
        assert_eq!(
            trading_event_phase(at(LAST_SLICES_MS)),
            TradingEventPhase::Dispersal
        );
        assert_eq!(
            trading_event_phase(at(EVENT_MS - 1)),
            TradingEventPhase::Dispersal
        );
        assert_eq!(
            trading_event_phase(at(EVENT_MS)),
            TradingEventPhase::Inactive
        );
        assert_eq!(
            trading_event_phase(at(CYCLE_MS - 1)),
            TradingEventPhase::Inactive
        );
        assert_eq!(
            trading_event_phase(at(CYCLE_MS)),
            TradingEventPhase::Gathering
        );
    }

    #[test]
    fn pizza_lunch_changes_only_the_tray_and_never_adds_a_crowd() {
        let bg = Rgb { r: 1, g: 2, b: 3 };
        let pos = Point { x: 22, y: 16 };
        let mut lunch = RgbBuffer::filled(40, 32, bg);
        paint_trading_lunch(&mut lunch, pos, at(EVENT_MS));
        assert!(lunch.as_slice().iter().all(|pixel| *pixel == bg));
        paint_trading_lunch(&mut lunch, pos, at(0));
        let mut count = 0;
        for y in 0..lunch.height() {
            for x in 0..lunch.width() {
                if lunch.get(x, y) != bg {
                    count += 1;
                    assert!(
                        x.abs_diff(pos.x) <= 5 && ((pos.y - 3)..=(pos.y + 4)).contains(&y),
                        "unexpected actor or foreground pixel at {x},{y}"
                    );
                }
            }
        }
        assert!(count > 35);
        let early = lunch.as_slice().to_vec();
        paint_trading_lunch(&mut lunch, pos, at(EVENT_MS - 1));
        assert_ne!(lunch.as_slice(), early);
        paint_trading_lunch(&mut lunch, Point { x: 0, y: 0 }, at(0));
    }
}
