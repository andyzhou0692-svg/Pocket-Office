use super::{frame, inhale, rect, rgb};
use image::{buffer::ConvertBuffer as _, imageops, RgbImage, RgbaImage};
use std::{sync::LazyLock, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompanionPose {
    Nap,
    HandRaised,
    Working,
    Coffee,
}

const CEL_WIDTH: u32 = 112;
const CEL_HEIGHT: u32 = 116;
const CANVAS_HEIGHT: u32 = 120;
const TABLE: u32 = 110;
const NAP_SHOULDER: u32 = 88;
const POSES: [CompanionPose; 4] = [
    CompanionPose::Nap,
    CompanionPose::HandRaised,
    CompanionPose::Working,
    CompanionPose::Coffee,
];

fn backdrop() -> RgbImage {
    let mut im = RgbImage::from_pixel(CEL_WIDTH, CANVAS_HEIGHT, rgb(0x34455b));
    // One quiet bay from the office; keep the skyline under the faces.
    rect(&mut im, 2, 5, 108, 93, 0x586879);
    frame(&mut im, 2, 5, 108, 93, 0x263544, 0x73838b);
    rect(&mut im, 5, 8, 102, 84, 0x72899c);
    for (y, c) in [
        (10, 0x798e9e),
        (26, 0x8094a1),
        (43, 0x879aa4),
        (61, 0x91a1a7),
    ] {
        rect(&mut im, 5, y, 102, 16, c);
    }
    for (x, y, w) in [
        (5, 64, 7),
        (12, 66, 3),
        (15, 60, 4),
        (19, 65, 6),
        (25, 62, 5),
        (30, 64, 9),
        (39, 61, 4),
        (43, 65, 7),
        (50, 63, 4),
        (54, 66, 8),
        (62, 64, 6),
        (68, 62, 3),
        (71, 65, 7),
        (78, 61, 5),
        (83, 64, 9),
        (92, 60, 4),
        (96, 65, 6),
        (102, 63, 5),
    ] {
        rect(&mut im, x, y, w, 70 - y, 0x617485);
    }
    rect(&mut im, 5, 70, 102, 22, 0x5e7a8c);
    for (x, y, w) in [
        (7, 74, 12),
        (25, 76, 8),
        (72, 75, 16),
        (94, 78, 7),
        (14, 85, 9),
        (51, 82, 7),
        (85, 87, 13),
    ] {
        rect(&mut im, x, y, w, 1, 0x8199a4);
    }
    for x in [30, 84] {
        rect(&mut im, x, 8, 2, 84, 0x43576a);
        rect(&mut im, x + 2, 8, 1, 84, 0x64788a);
    }
    rect(&mut im, 2, 92, 108, 3, 0x3a4c5e);
    rect(&mut im, 0, TABLE - 5, CEL_WIDTH, 5, 0xaf805a);
    rect(&mut im, 0, TABLE - 4, CEL_WIDTH, 3, 0xd0a37a);
    rect(&mut im, 0, TABLE, CEL_WIDTH, 2, 0xe1bb90);
    rect(&mut im, 0, TABLE + 2, CEL_WIDTH, 8, 0x8d654a);
    rect(&mut im, 0, TABLE + 3, CEL_WIDTH, 1, 0x694e40);
    im
}

fn portrait(index: usize, breath: bool) -> RgbImage {
    static ATLAS: LazyLock<RgbaImage> = LazyLock::new(|| {
        image::load_from_memory_with_format(
            include_bytes!("companion.png"),
            image::ImageFormat::Png,
        )
        .expect("embedded companion atlas must be a PNG")
        .into_rgba8()
    });
    let mut stage: RgbaImage = backdrop().convert();
    let sprite = RgbaImage::from_fn(CEL_WIDTH, CEL_HEIGHT, |x, y| {
        let src_y = if breath && y < NAP_SHOULDER { y + 1 } else { y };
        *ATLAS.get_pixel(index as u32 * CEL_WIDTH + x, src_y)
    });
    imageops::overlay(
        &mut stage,
        &sprite,
        0,
        i64::from(TABLE) - i64::from(CEL_HEIGHT) + 1,
    );
    stage.convert()
}

pub(crate) fn companion(
    pose: CompanionPose,
    width: u32,
    height: u32,
    elapsed: Duration,
) -> RgbImage {
    static PLATES: LazyLock<[RgbImage; 5]> = LazyLock::new(|| {
        [
            portrait(0, false),
            portrait(1, false),
            portrait(2, false),
            portrait(3, false),
            portrait(0, true),
        ]
    });
    if width == 0 || height == 0 {
        return RgbImage::new(width, height);
    }
    let index = if pose == CompanionPose::Nap && inhale(elapsed) {
        POSES.len()
    } else {
        pose as usize
    };
    let plate = &PLATES[index];
    let (w, h) = if u64::from(width) * u64::from(CANVAS_HEIGHT)
        <= u64::from(height) * u64::from(CEL_WIDTH)
    {
        (
            width,
            (u64::from(width) * u64::from(CANVAS_HEIGHT) / u64::from(CEL_WIDTH)).max(1) as u32,
        )
    } else {
        (
            (u64::from(height) * u64::from(CEL_WIDTH) / u64::from(CANVAS_HEIGHT)).max(1) as u32,
            height,
        )
    };
    let scaled = imageops::resize(plate, w, h, imageops::FilterType::Nearest);
    if (w, h) == (width, height) {
        return scaled;
    }
    let mut out = RgbImage::from_pixel(width, height, rgb(0x293849));
    imageops::replace(
        &mut out,
        &scaled,
        i64::from((width - w) / 2),
        i64::from((height - h) / 2),
    );
    out
}
