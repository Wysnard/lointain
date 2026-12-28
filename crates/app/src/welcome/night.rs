//! The welcome's pictures of the browser at night, worked out from the day's when the Mac is dark:
//! pale ground turns deep and dark words turn pale, and a photograph stays one, only dimmer. It runs
//! once for each picture, on the thread that decodes it.

use rune::color::{srgb_decode, srgb_encode};

/// Left, top, right and bottom, as shares of the picture.
type Rect = [f32; 4];

/// A part of a picture that is one surface: its grey by day, and how light it is at night (OKLab).
struct Ground {
    at: Rect,
    day: u8,
    night: f32,
}

pub(super) struct Picture {
    grounds: &'static [Ground],
    /// Photographs, and how much of their light is left.
    photos: &'static [(Rect, f32)],
    /// Where a landscape rises from the bottom of a page: from its top edge down.
    land: Option<Rect>,
}

const SIDEBAR: Rect = [0.0, 0.0, 1.0, 1.0];
const PAGE: Rect = [0.199, 0.008, 0.993, 0.992];
const DOLOMITES: Rect = [0.306, 0.2205, 0.884, 0.6005];
const FRAME_NIGHT: f32 = 0.30;
const PAGE_NIGHT: f32 = 0.235;

pub(super) const ACTIVE: Picture = Picture {
    grounds: &[Ground { at: SIDEBAR, day: 0xF3, night: FRAME_NIGHT }, Ground { at: PAGE, day: 0xFF, night: PAGE_NIGHT }],
    photos: &[(DOLOMITES, 0.72)],
    land: None,
};
/// The page and the sidebar are under the bar's scrim, so they are darker, and the bar is not.
pub(super) const COMMAND: Picture = Picture {
    grounds: &[
        Ground { at: SIDEBAR, day: 0xD9, night: 0.22 },
        Ground { at: PAGE, day: 0xE3, night: 0.18 },
        Ground { at: [0.3325, 0.08, 0.864, 0.455], day: 0xF4, night: 0.29 },
    ],
    photos: &[
        ([0.306, 0.2205, 0.3325, 0.6005], 0.45),
        ([0.3325, 0.455, 0.864, 0.6005], 0.45),
        ([0.864, 0.2205, 0.884, 0.6005], 0.45),
    ],
    land: None,
};
pub(super) const SPLIT: Picture = Picture {
    grounds: &[Ground { at: SIDEBAR, day: 0xF3, night: FRAME_NIGHT }, Ground { at: [0.199, 0.008, 0.640, 0.992], day: 0xFF, night: PAGE_NIGHT }, Ground { at: [0.647, 0.008, 0.993, 0.992], day: 0xFF, night: PAGE_NIGHT }],
    photos: &[([0.232, 0.2255, 0.604, 0.4855], 0.72)],
    land: None,
};
pub(super) const PERSONAL: Picture = Picture {
    grounds: &[Ground { at: SIDEBAR, day: 0xF3, night: FRAME_NIGHT }, Ground { at: PAGE, day: 0xFF, night: PAGE_NIGHT }],
    photos: &[],
    land: Some([0.199, 0.60, 0.993, 0.992]),
};
pub(super) const AGENT: Picture = Picture {
    grounds: &[
        Ground { at: SIDEBAR, day: 0xF3, night: FRAME_NIGHT },
        Ground { at: [0.2015, 0.008, 0.993, 0.992], day: 0xFF, night: PAGE_NIGHT },
        Ground { at: [0.4138, 0.774, 0.7805, 0.9707], day: 0xFB, night: 0.29 },
    ],
    photos: &[],
    land: None,
};

/// How light a grey is in OKLab, and the grey that light.
fn light(grey: f32) -> f32 {
    srgb_decode(grey / 255.0).cbrt()
}
fn grey(light: f32) -> f32 {
    srgb_encode(light.clamp(0.0, 1.0).powi(3)) * 255.0
}

/// What each grey of a ground becomes: the further it was from the ground by day, the further at
/// night, the other way. What was paler than it, such as the open tab, is still lighter.
fn table(g: &Ground) -> [f32; 256] {
    let ground = light(f32::from(g.day));
    std::array::from_fn(|v| {
        let away = ground - light(v as f32);
        grey(if away >= 0.0 { g.night + away * 0.88 } else { g.night - away * 1.7 })
    })
}

pub(super) fn turn(picture: &Picture, rgba: &mut [u8], w: usize, h: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let tables: Vec<_> = picture.grounds.iter().map(|g| (g.at, table(g))).collect();
    let holds = |r: &Rect, x: f32, y: f32| r[0] <= x && x < r[2] && r[1] <= y && y < r[3];
    let page = grey(PAGE_NIGHT);
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
        let day = [px[0], px[1], px[2]].map(f32::from);
        let luma = 0.2126 * day[0] + 0.7152 * day[1] + 0.0722 * day[2];
        let night = if let Some((_, left)) = picture.photos.iter().find(|(at, _)| holds(at, x, y)) {
            day.map(|c| c * left)
        } else if let Some(land) = picture.land.as_ref().filter(|r| holds(r, x, y)) {
            // By day it is a pale veil, darker where the land is. The moon lights the mist instead.
            let veil = ((y - land[1]) / (land[3] - land[1])).clamp(0.0, 1.0) * 66.0;
            [page + (veil - (255.0 - luma)).clamp(0.0, 66.0) * 1.1; 3]
        } else {
            let turned = tables.iter().rev().find(|(at, _)| holds(at, x, y)).map_or(luma, |(_, t)| t[luma.round().clamp(0.0, 255.0) as usize]);
            day.map(|c| turned + (c - luma) * 0.9)
        };
        for (to, c) in px.iter_mut().zip(night) {
            *to = c.round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page and the sidebar are deep, the words on them pale, and a photograph keeps its colours.
    #[test]
    fn a_picture_of_the_browser_turns_to_night() {
        let (w, h) = (1000, 1000);
        let mut px: Vec<u8> = [255u8, 255, 255, 255].repeat(w * h);
        let at = |x: usize, y: usize| (y * w + x) * 4;
        for (x, y, c) in [(100, 700, [0xF3; 3]), (100, 710, [0x17; 3]), (500, 700, [0xFF; 3]), (500, 710, [0x17; 3]), (500, 400, [200, 120, 60])] {
            px[at(x, y)..at(x, y) + 3].copy_from_slice(&c);
        }
        turn(&ACTIVE, &mut px, w, h);
        let got = |x, y| [px[at(x, y)], px[at(x, y) + 1], px[at(x, y) + 2]];
        assert!(got(100, 700)[0] < 0x34 && got(500, 700)[0] < 0x22, "{:?} {:?}", got(100, 700), got(500, 700));
        assert!(got(100, 710)[0] > 0xC0 && got(500, 710)[0] > 0xC0);
        assert_eq!(got(500, 400), [144, 86, 43]);
    }

    /// The rectangles above are measured on the real pictures: with another one, its sidebar, its
    /// page or its photograph would be off, and this says so.
    #[test]
    fn every_real_picture_turns_to_night() {
        let cases: [(&str, &[u8], &Picture, Option<[f32; 2]>); 6] = [
            ("active", crate::welcome::PREVIEW_ACTIVE_JPG, &ACTIVE, Some([0.6, 0.35])),
            ("command", crate::welcome::PREVIEW_COMMAND_JPG, &COMMAND, Some([0.6, 0.55])),
            ("split", crate::welcome::PREVIEW_SPLIT_JPG, &SPLIT, Some([0.4, 0.35])),
            ("personal", crate::welcome::PREVIEW_PERSONAL_JPG, &PERSONAL, None),
            ("agent", crate::welcome::PREVIEW_AGENT_JPG, &AGENT, None),
            ("agent-codex", crate::welcome::PREVIEW_CODEX_JPG, &AGENT, None),
        ];
        for (name, jpg, picture, photo) in cases {
            let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
            let raw = cache.load(jpg);
            raw.wait().unwrap();
            let (w, h, day) = raw.to_rgba().unwrap();
            let (w, h) = (w as usize, h as usize);
            let mut night = day.clone();
            turn(picture, &mut night, w, h);
            let luma = |px: &[u8], [x, y]: [f32; 2]| {
                let i = ((y * h as f32) as usize * w + (x * w as f32) as usize) * 4;
                0.2126 * f32::from(px[i]) + 0.7152 * f32::from(px[i + 1]) + 0.0722 * f32::from(px[i + 2])
            };
            for (what, at) in [("sidebar", [0.1, 0.7]), ("page", [0.95, 0.3])] {
                assert!(luma(&day, at) > 200.0 && luma(&night, at) < 60.0, "{name}: the {what} is {} by night", luma(&night, at));
            }
            // No pale ground is left anywhere but in a photograph and its words.
            let pale = night.chunks_exact(4).filter(|p| p[..3].iter().all(|c| *c > 150)).count();
            assert!(pale * 100 < w * h * 4, "{name}: {}% is pale", pale * 100 / (w * h));
            if let Some(at) = photo {
                assert!(luma(&night, at) < luma(&day, at) && luma(&night, at) > luma(&day, at) * 0.4, "{name}: the photograph is only dimmer");
            }
        }
    }
}
