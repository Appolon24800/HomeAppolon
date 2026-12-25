//! Stand-ins for posters and logos, and the colors of a phone.

use std::sync::Arc;

use image::{ImageFormat, Rgb, RgbImage};

fn hash(text: &str) -> u32 {
    text.bytes().fold(2_166_136_261, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

fn hue(hash: u32, light: f32) -> [f32; 3] {
    let at = (hash % 360) as f32 / 60.;
    let x = 1. - (at % 2. - 1.).abs();
    let (r, g, b) = match at as u32 {
        0 => (1., x, 0.),
        1 => (x, 1., 0.),
        2 => (0., 1., x),
        3 => (0., x, 1.),
        4 => (x, 0., 1.),
        _ => (1., 0., x),
    };
    [r, g, b].map(|c: f32| (0.25 + c * 0.6) * light * 255.)
}

pub(super) fn draw(url: &str, square: bool) -> Option<Arc<[u8]>> {
    if let Some(name) = url.strip_prefix("demo:logo/") {
        let [r, g, b] = hue(hash(name), 1.).map(|c| c as u8);
        let inner = match hash(name) % 3 {
            0 => "<circle cx='32' cy='32' r='14' fill='white'/>",
            1 => "<path d='M22 16 L48 32 L22 48 Z' fill='white'/>",
            _ => "<rect x='18' y='18' width='28' height='28' rx='6' fill='white'/>",
        };
        return Some(
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 64 64'><circle cx='32' \
                 cy='32' r='30' fill='rgb({r},{g},{b})'/>{inner}</svg>"
            )
            .into_bytes()
            .into(),
        );
    }
    // Some titles have no picture anywhere.
    if url.contains("missing") {
        return None;
    }
    let seed = hash(url);
    let wide = url.contains("fanart") || url.contains("banner");
    let (width, height) = match (wide, square) {
        (true, _) => (640, 360),
        (false, true) => (300, 300),
        (false, false) => (300, 450),
    };
    let (top, bottom) = (hue(seed, 0.85), hue(seed / 7 + 40, 0.3));
    let (cx, cy, radius) = (
        (seed % width) as f32,
        (height / 3 + seed / 13 % (height / 3)) as f32,
        (40 + seed % 70) as f32,
    );
    let picture = RgbImage::from_fn(width, height, |x, y| {
        let share = y as f32 / height as f32;
        let round = ((x as f32 - cx).hypot(y as f32 - cy) - radius).clamp(0., 1.);
        let lift = (1. - round) * 60.;
        Rgb([0, 1, 2].map(|i| (top[i] + (bottom[i] - top[i]) * share + lift).min(255.) as u8))
    });
    let mut body = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut body, ImageFormat::Png).ok()?;
    Some(body.into_inner().into())
}

/// The palette Android makes from a blue wallpaper.
pub(super) fn system_colors() -> Vec<(String, u32)> {
    const STEPS: [u32; 13] = [0, 10, 50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000];
    const PALETTES: [(&str, [u32; 13]); 5] = [
        (
            "accent1",
            [
                0xffffff, 0xfdfbff, 0xecf0ff, 0xd9e2ff, 0xb0c6ff, 0x86aaff, 0x6a8fe4, 0x4f74c9,
                0x335bae, 0x144296, 0x002d6e, 0x001945, 0x000000,
            ],
        ),
        (
            "accent2",
            [
                0xffffff, 0xfdfbff, 0xecf0ff, 0xdce2f9, 0xc0c6dc, 0xa5abc0, 0x8a90a5, 0x70778b,
                0x585e71, 0x404659, 0x2a3042, 0x151b2c, 0x000000,
            ],
        ),
        (
            "accent3",
            [
                0xffffff, 0xfffbff, 0xffebfa, 0xfed7fa, 0xe1bbdd, 0xc4a0c1, 0xa886a5, 0x8d6c8b,
                0x735471, 0x593d59, 0x412741, 0x2a122c, 0x000000,
            ],
        ),
        (
            "neutral1",
            [
                0xffffff, 0xfdfbff, 0xf2f0f4, 0xe3e2e6, 0xc7c6ca, 0xababaf, 0x909094, 0x76777a,
                0x5e5e62, 0x46464a, 0x303034, 0x1b1b1f, 0x000000,
            ],
        ),
        (
            "neutral2",
            [
                0xffffff, 0xfdfbff, 0xf0f0fa, 0xe1e2ec, 0xc5c6d0, 0xaaabb4, 0x8f9099, 0x757780,
                0x5c5e67, 0x44464f, 0x2e3038, 0x191b23, 0x000000,
            ],
        ),
    ];
    PALETTES
        .iter()
        .flat_map(|(name, colors)| {
            STEPS
                .iter()
                .zip(colors)
                .map(move |(step, color)| (format!("system_{name}_{step}"), 0xff00_0000 | color))
        })
        .collect()
}
