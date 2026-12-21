//! A conversation stays in the room, above its actual speaker, not in the elevator controls.
use super::{
    aa_text, badge, badge_height, paint_text, seated, title, Action, Actor, Rgb, RgbImage, Room,
    BADGE_FONT, BRASS, CANVAS, INK, PAPER,
};

const FONT: f32 = 23.;
const MAX_TEXT_WIDTH: i32 = 308;
const PAD_X: i32 = 12;
const PAD_Y: i32 = 7;
const MARGIN: i32 = 6;
const BEAK: i32 = 7;

#[derive(Copy, Clone)]
struct Card {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Card {
    fn overlaps(self, b: Self) -> bool {
        self.x < b.x + b.w + MARGIN
            && b.x < self.x + self.w + MARGIN
            && self.y < b.y + b.h + MARGIN
            && b.y < self.y + self.h + MARGIN
    }

    fn above(x: i32, top: i32, w: i32, h: i32, occupied: &[Self]) -> Self {
        let x = (x - w / 2).clamp(MARGIN, CANVAS.0 as i32 - w - MARGIN);
        let y = (top - super::badge_height() - BEAK - MARGIN - h).max(MARGIN);
        let mut card = Self { x, y, w, h };
        // At the serving counter a listener's badge may be higher than
        // the speaker's. Lift just enough to keep the pointer over its owner.
        for _ in 0..occupied.len() {
            let Some(ceiling) = occupied
                .iter()
                .filter(|b| card.overlaps(**b))
                .map(|b| b.y)
                .min()
            else {
                break;
            };
            let candidate = ceiling - MARGIN - BEAK - h;
            if candidate < MARGIN {
                break;
            }
            card.y = candidate;
        }
        // At most one speaker per real venue, but independent conversations
        // can be neighbors after projection. Try above, then alongside.
        if occupied.iter().any(|b| card.overlaps(*b)) {
            let start = card;
            'search: for dy in [0, -h - MARGIN, h + MARGIN] {
                for dx in [0, w / 2 + MARGIN, -w / 2 - MARGIN, w + MARGIN, -w - MARGIN] {
                    card.x = (start.x + dx).clamp(MARGIN, CANVAS.0 as i32 - w - MARGIN);
                    card.y = (start.y + dy).clamp(MARGIN, CANVAS.1 as i32 - h - MARGIN);
                    if !occupied.iter().any(|b| card.overlaps(*b)) {
                        break 'search;
                    }
                }
            }
        }
        card
    }

    fn name(x: i32, crown: i32, w: i32, others: &[Self]) -> Self {
        let h = badge_height();
        let clip = |v: i32| v.clamp(MARGIN, CANVAS.0 as i32 - w - MARGIN);
        let mut card = Self {
            x: clip(x - w / 2),
            y: (crown - h).max(MARGIN),
            w,
            h,
        };
        if !others.iter().any(|b| card.overlaps(*b)) {
            return card;
        }
        let natural = card.x;
        // Keep names attached to their own crowns. Use the space to either
        // side before resorting to a second line for a tightly packed group.
        for _ in 0..=others.len() {
            let left = std::iter::once(natural)
                .chain(
                    others
                        .iter()
                        .flat_map(|b| [b.x - w - MARGIN, b.x + b.w + MARGIN]),
                )
                .map(clip)
                .filter(|left| *left <= x && x <= left + w)
                .filter(|left| {
                    !others
                        .iter()
                        .any(|b| (Self { x: *left, ..card }).overlaps(*b))
                })
                .min_by_key(|left| (natural - left).abs());
            if let Some(left) = left {
                card.x = left;
                return card;
            }
            card.y = (card.y - h - MARGIN).max(MARGIN);
        }
        card
    }
}

pub(super) fn faces_left(subject: &Actor, actors: &[Actor], room: Room) -> bool {
    const EARSHOT: i32 = 120;
    // A standing listener looks toward someone speaking nearby; this pose
    // does not create a turn or make anyone a conversation participant.
    actors
        .iter()
        .filter(|other| {
            other.id != subject.id
                && (subject.speech.is_some() || other.speech.is_some())
                && matches!(other.action, Action::Coffee | Action::Stand)
                && seated(room, other).is_none()
        })
        .map(|other| {
            (
                (other.at.x - subject.at.x).pow(2) + (other.at.y - subject.at.y).pow(2),
                other,
            )
        })
        .filter(|(dist, _)| *dist <= EARSHOT.pow(2))
        .min_by_key(|(dist, other)| (*dist, other.id))
        .is_some_and(|(_, other)| other.at.x < subject.at.x)
}

fn wrap(text: &str) -> Vec<&str> {
    let mut rest = text.trim();
    let mut lines = Vec::new();
    while !rest.is_empty() {
        if aa_text::text_width(rest, FONT) <= MAX_TEXT_WIDTH {
            lines.push(rest);
            break;
        }
        let end = rest
            .match_indices(' ')
            .map(|(i, _)| i)
            .take_while(|i| aa_text::text_width(&rest[..*i], FONT) <= MAX_TEXT_WIDTH)
            .last()
            .or_else(|| rest.find(' '))
            .unwrap_or(rest.len());
        lines.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    lines
}

pub(super) fn paint(bg: &mut RgbImage, badges: &mut [(&Actor, i32, i32)]) {
    badges.sort_by_key(|(a, x, y)| (*y, *x, a.id));
    let mut names = Vec::new();
    for &(a, x, top) in badges.iter() {
        let short: String = title(&a.label).chars().take(20).collect();
        let card = Card::name(x, top, aa_text::text_width(&short, BADGE_FONT), &names);
        badge(bg, a, &short, card.x, card.y);
        names.push(card);
    }
    let mut occupied = names;
    for &(a, x, top) in badges.iter() {
        let Some(text) = a.speech.as_deref() else {
            continue;
        };
        let lines = wrap(text);
        let w = lines
            .iter()
            .map(|line| aa_text::text_width(line, FONT))
            .max()
            .unwrap_or(0)
            + PAD_X * 2;
        let stride = aa_text::line_height(FONT);
        let h = lines.len() as i32 * stride + 2 * PAD_Y;
        let card = Card::above(x, top, w, h, &occupied);
        occupied.push(card);
        for yy in 0..h {
            for xx in 0..w {
                let border = xx == 0 || yy == 0 || xx == w - 1 || yy == h - 1;
                bg.put_pixel(
                    (card.x + xx) as u32,
                    (card.y + yy) as u32,
                    Rgb(if border { BRASS } else { INK }),
                );
            }
        }
        let beak_x = x.clamp(card.x + PAD_X, card.x + w - PAD_X);
        for dy in 0..BEAK {
            let radius = BEAK - dy - 1;
            for dx in -radius..=radius {
                if let Some(p) =
                    bg.get_pixel_mut_checked((beak_x + dx) as u32, (card.y + h + dy) as u32)
                {
                    *p = Rgb(if dx.abs() == radius { BRASS } else { INK });
                }
            }
        }
        for (row, line) in lines.iter().enumerate() {
            paint_text(
                bg,
                line,
                card.x + PAD_X,
                card.y + PAD_Y + row as i32 * stride,
                FONT,
                PAPER,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lunch_remark_clears_the_neighbor_and_points_to_the_speaker() {
        let neighbor = Card::name(840, 254, 60, &[]);
        let card = Card::above(990, 296, 285, 64, &[neighbor]);
        assert!(!card.overlaps(neighbor));
        assert!((card.x..card.x + card.w).contains(&990));
        assert!(card.y + card.h + BEAK <= neighbor.y - MARGIN);
        assert!(
            card.y + card.h + BEAK >= neighbor.y - 2 * MARGIN,
            "avoid a detached bubble"
        );
    }

    #[test]
    fn a_complete_turn_wraps_and_neighboring_speakers_get_distinct_cards() {
        let phrase = "Two people by the coffee pot should both be able to finish their sentence.";
        let lines = wrap(phrase);
        assert!(lines.len() > 1);
        assert_eq!(lines.join(" "), phrase);
        assert!(lines
            .iter()
            .all(|line| aa_text::text_width(line, FONT) <= MAX_TEXT_WIDTH));
        let speaker_name = Card::name(180, 220, 44, &[]);
        let neighbor_name = Card::name(240, 220, 161, &[speaker_name]);
        assert!(!speaker_name.overlaps(neighbor_name));
        assert_eq!(speaker_name.y, neighbor_name.y);
        for x in [0, 320, CANVAS.0 as i32 - 1] {
            let card = Card::above(x, 260, 265, 60, &[]);
            assert!(card.x >= 0 && card.x + card.w <= CANVAS.0 as i32);
            let second = Card::above(x + 14, 260, 265, 60, &[card]);
            assert!(!card.overlaps(second));
        }
    }
}
