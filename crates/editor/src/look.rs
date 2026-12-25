//! How a clip looks: its placement (crop, turn, zoom, mirror, opacity,
//! blending), its mask, its colors, and removing its background, whatever
//! it is or a green or blue one.

use serde::{Deserialize, Serialize};

use crate::cutout::Cutout;
use crate::mask::Mask;
pub use crate::pixels::for_rows;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Size relative to how the clip sits in the frame. Overlays also have
    /// their own scale.
    pub zoom: f32,
    /// How far the center moved from where the clip sits (the middle, or an
    /// overlay's position), in frame widths and heights.
    pub offset: (f32, f32),
    /// Degrees clockwise.
    pub rotation: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// 0 (invisible) to 1.
    pub opacity: f32,
    pub color: ColorAdjust,
    pub key: Option<ChromaKey>,
    /// A ready-made style, under the color settings.
    pub filter: Option<Filter>,
    /// What is cut off each side; the rest fits the frame anew.
    pub crop: Crop,
    pub mask: Option<Mask>,
    /// How an overlay mixes with what is under it. The main track has
    /// nothing under it.
    pub blend: BlendMode,
    /// Keeps the people and takes away what is behind them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cutout: Option<Cutout>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset: (0.0, 0.0),
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            opacity: 1.0,
            color: ColorAdjust::default(),
            key: None,
            filter: None,
            crop: Crop::default(),
            mask: None,
            blend: BlendMode::Normal,
            cutout: None,
        }
    }
}

impl Look {
    pub fn clamped(self) -> Self {
        Self {
            zoom: self.zoom.clamp(MIN_ZOOM, MAX_ZOOM),
            offset: (self.offset.0.clamp(-1.5, 1.5), self.offset.1.clamp(-1.5, 1.5)),
            // Kept in -180..180, so a full turn is no turn.
            rotation: (self.rotation + 180.0).rem_euclid(360.0) - 180.0,
            opacity: self.opacity.clamp(0.0, 1.0),
            color: self.color.clamped(),
            key: self.key.map(|key| ChromaKey { strength: key.strength.clamp(0.0, 1.0), ..key }),
            filter: self.filter.map(|filter| Filter { strength: filter.strength.clamp(0.0, 1.0), ..filter }),
            crop: self.crop.clamped(),
            mask: self.mask.map(Mask::clamped),
            cutout: self.cutout.map(Cutout::clamped),
            ..self
        }
    }

    /// The clip sits as it would without any of the placement settings.
    pub fn in_place(&self) -> bool {
        let colors = Self {
            color: self.color,
            key: self.key,
            filter: self.filter,
            crop: self.crop,
            mask: self.mask,
            blend: self.blend,
            cutout: self.cutout,
            ..Self::default()
        };
        *self == colors
    }
}

/// Fractions of the picture cut off each side, before it is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crop {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Crop {
    /// The least a crop leaves of either side.
    pub const MIN_LEFT: f32 = 0.05;

    fn clamped(self) -> Self {
        let pair = |a: f32, b: f32| {
            let a = a.clamp(0.0, 1.0 - Self::MIN_LEFT);
            (a, b.clamp(0.0, 1.0 - Self::MIN_LEFT - a))
        };
        let ((left, right), (top, bottom)) = (pair(self.left, self.right), pair(self.top, self.bottom));
        Self { left, right, top, bottom }
    }

    /// How much is left of the width and of the height.
    pub fn kept(&self) -> (f32, f32) {
        (1.0 - self.left - self.right, 1.0 - self.top - self.bottom)
    }
}

/// How the colors of an overlay mix with those under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
    Difference,
}

impl BlendMode {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::Add,
        Self::Difference,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::Add => "Add",
            Self::Difference => "Difference",
        }
    }
}

/// Color settings, each -1 to 1 (0 leaves the picture alone), but for
/// `fade` and `vignette`, which go from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorAdjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Cold (blue) to warm (orange).
    pub temperature: f32,
    /// Washed-out blacks, like old film.
    pub fade: f32,
    /// Darker corners.
    pub vignette: f32,
    /// Turns every color around the wheel, half a turn either way.
    pub hue: f32,
    /// Bright parts darker or brighter.
    pub highlights: f32,
    /// Dark parts darker or brighter.
    pub shadows: f32,
    /// Green to magenta.
    pub tint: f32,
}

impl ColorAdjust {
    const NONE: Self = Self {
        brightness: 0.0,
        contrast: 0.0,
        saturation: 0.0,
        temperature: 0.0,
        fade: 0.0,
        vignette: 0.0,
        hue: 0.0,
        highlights: 0.0,
        shadows: 0.0,
        tint: 0.0,
    };

    fn clamped(self) -> Self {
        Self {
            brightness: self.brightness.clamp(-1.0, 1.0),
            contrast: self.contrast.clamp(-1.0, 1.0),
            saturation: self.saturation.clamp(-1.0, 1.0),
            temperature: self.temperature.clamp(-1.0, 1.0),
            fade: self.fade.clamp(0.0, 1.0),
            vignette: self.vignette.clamp(0.0, 1.0),
            hue: self.hue.clamp(-1.0, 1.0),
            highlights: self.highlights.clamp(-1.0, 1.0),
            shadows: self.shadows.clamp(-1.0, 1.0),
            tint: self.tint.clamp(-1.0, 1.0),
        }
    }
}

/// Ready-made color settings, the ones [`FilterKind`] started from.
pub const FILTERS: [(&str, ColorAdjust); 9] = {
    const fn color(
        brightness: f32,
        contrast: f32,
        saturation: f32,
        temperature: f32,
        fade: f32,
        vignette: f32,
    ) -> ColorAdjust {
        ColorAdjust { brightness, contrast, saturation, temperature, fade, vignette, ..ColorAdjust::NONE }
    }
    [
        ("None", color(0.0, 0.0, 0.0, 0.0, 0.0, 0.0)),
        ("Vivid", color(0.05, 0.15, 0.35, 0.0, 0.0, 0.0)),
        ("Warm", color(0.05, 0.05, 0.1, 0.4, 0.0, 0.0)),
        ("Cool", color(0.0, 0.08, 0.0, -0.4, 0.0, 0.0)),
        ("Cinema", color(-0.05, 0.25, -0.15, 0.15, 0.1, 0.35)),
        ("Vintage", color(0.05, -0.1, -0.35, 0.35, 0.35, 0.3)),
        ("Soft", color(0.12, -0.2, -0.1, 0.1, 0.15, 0.0)),
        ("B&W", color(0.0, 0.1, -1.0, 0.0, 0.0, 0.0)),
        ("Noir", color(-0.1, 0.45, -1.0, 0.0, 0.0, 0.5)),
    ]
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyColor {
    Green,
    Blue,
}

/// Makes a green or blue background see-through.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChromaKey {
    pub color: KeyColor,
    /// How much counts as background, 0 to 1.
    pub strength: f32,
}

/// A named style over the whole picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    pub kind: FilterKind,
    /// 0 (the original) to 1.
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
    Vivid,
    Warm,
    Cool,
    Cinema,
    Vintage,
    Soft,
    BlackAndWhite,
    Noir,
    TealOrange,
    Sunset,
    GoldenHour,
    Ocean,
    Forest,
    Moody,
    Pastel,
    Rose,
    Neon,
    Sepia,
    Polaroid,
    Nineties,
    Bleached,
}

impl FilterKind {
    pub const ALL: [Self; 21] = [
        Self::Vivid,
        Self::Warm,
        Self::Cool,
        Self::Cinema,
        Self::Vintage,
        Self::Soft,
        Self::BlackAndWhite,
        Self::Noir,
        Self::TealOrange,
        Self::Sunset,
        Self::GoldenHour,
        Self::Ocean,
        Self::Forest,
        Self::Moody,
        Self::Pastel,
        Self::Rose,
        Self::Neon,
        Self::Sepia,
        Self::Polaroid,
        Self::Nineties,
        Self::Bleached,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vivid => "Vivid",
            Self::Warm => "Warm",
            Self::Cool => "Cool",
            Self::Cinema => "Cinema",
            Self::Vintage => "Vintage",
            Self::Soft => "Soft",
            Self::BlackAndWhite => "B&W",
            Self::Noir => "Noir",
            Self::TealOrange => "Teal & orange",
            Self::Sunset => "Sunset",
            Self::GoldenHour => "Golden hour",
            Self::Ocean => "Ocean",
            Self::Forest => "Forest",
            Self::Moody => "Moody",
            Self::Pastel => "Pastel",
            Self::Rose => "Rose",
            Self::Neon => "Neon",
            Self::Sepia => "Sepia",
            Self::Polaroid => "Polaroid",
            Self::Nineties => "90s video",
            Self::Bleached => "Bleached",
        }
    }

    fn grade(self) -> Grade {
        let color = ColorAdjust::NONE;
        let plain = |index: usize| Grade { color: FILTERS[index].1, ..Grade::default() };
        // Shadows, then highlights, as (red, green, blue).
        let toned = |color, shadows, highlights| Grade { color, shadows, highlights };
        const NONE: (i16, i16, i16) = (0, 0, 0);
        match self {
            Self::Vivid => plain(1),
            Self::Warm => plain(2),
            Self::Cool => plain(3),
            Self::Cinema => plain(4),
            Self::Vintage => plain(5),
            Self::Soft => plain(6),
            Self::BlackAndWhite => plain(7),
            Self::Noir => plain(8),
            Self::TealOrange => {
                toned(ColorAdjust { contrast: 0.12, saturation: 0.1, ..color }, (-22, 6, 24), (26, 4, -26))
            }
            Self::Sunset => toned(
                ColorAdjust { contrast: 0.08, saturation: 0.15, temperature: 0.25, ..color },
                (24, -8, 22),
                (22, 2, -22),
            ),
            Self::GoldenHour => toned(
                ColorAdjust { brightness: 0.06, temperature: 0.35, shadows: 0.15, ..color },
                (12, 4, -8),
                (16, 8, -20),
            ),
            Self::Ocean => toned(
                ColorAdjust { temperature: -0.25, contrast: 0.05, saturation: 0.1, ..color },
                (-18, 6, 22),
                (-10, 6, 8),
            ),
            Self::Forest => toned(
                ColorAdjust { contrast: 0.1, saturation: -0.1, tint: -0.25, ..color },
                (-10, 10, -2),
                (8, 8, -10),
            ),
            Self::Moody => toned(
                ColorAdjust {
                    brightness: -0.12,
                    contrast: 0.2,
                    saturation: -0.35,
                    highlights: -0.2,
                    vignette: 0.35,
                    ..color
                },
                (-6, 2, 12),
                NONE,
            ),
            Self::Pastel => toned(
                ColorAdjust { brightness: 0.18, contrast: -0.3, saturation: -0.15, fade: 0.3, ..color },
                (12, 4, 14),
                (6, 0, 4),
            ),
            Self::Rose => toned(
                ColorAdjust { brightness: 0.08, contrast: -0.05, tint: 0.2, ..color },
                (16, -4, 8),
                (14, -4, 4),
            ),
            Self::Neon => toned(
                ColorAdjust { contrast: 0.3, saturation: 0.5, ..color },
                (20, -20, 44),
                (10, -12, 24),
            ),
            Self::Sepia => {
                toned(ColorAdjust { contrast: 0.05, saturation: -1.0, ..color }, (22, 6, -14), (14, 0, -34))
            }
            Self::Polaroid => toned(
                ColorAdjust { brightness: 0.1, contrast: -0.12, saturation: -0.1, fade: 0.25, vignette: 0.15, ..color },
                (-4, 10, 18),
                (12, 6, -18),
            ),
            Self::Nineties => toned(
                ColorAdjust { contrast: -0.1, saturation: 0.25, tint: 0.12, fade: 0.2, ..color },
                (10, -4, 18),
                (4, 8, -6),
            ),
            Self::Bleached => {
                toned(ColorAdjust { brightness: 0.05, contrast: 0.45, saturation: -0.6, ..color }, NONE, NONE)
            }
        }
    }
}

/// Color settings, and color added to the dark and the bright parts.
#[derive(Clone, Copy, Default)]
struct Grade {
    color: ColorAdjust,
    /// (red, green, blue), in 255ths.
    shadows: (i16, i16, i16),
    highlights: (i16, i16, i16),
}

/// Removes the background and applies the colors to a BGRA picture with
/// premultiplied alpha.
pub fn apply(look: &Look, bgra: &mut [u8], width: usize) {
    let row = width.max(1) * 4;
    if let Some(key) = look.key {
        for_rows(bgra, row, |_, pixels| remove_background(key, pixels));
    }
    if let Some(filter) = look.filter.filter(|filter| filter.strength > 0.0) {
        apply_grade(filter.kind.grade(), filter.strength, bgra, width);
    }
    if look.color != ColorAdjust::default() {
        apply_grade(Grade { color: look.color, ..Grade::default() }, 1.0, bgra, width);
    }
}

/// `strength` of 1 is all of the grade, less keeps some of the original.
fn apply_grade(grade: Grade, strength: f32, bgra: &mut [u8], width: usize) {
    let row = width.max(1) * 4;
    let height = bgra.len() / row;
    let color = grade.color;
    // Brightness, contrast, temperature and fade are per channel: a table.
    let table = |warmth: f32, tint: f32| -> [f32; 256] {
        std::array::from_fn(|value| {
            let mut v = value as f32 / 255.0;
            v += color.brightness * 0.35;
            let gain = if color.contrast >= 0.0 { 1.0 + color.contrast * 1.2 } else { 1.0 + color.contrast * 0.7 };
            v = (v - 0.5) * gain + 0.5;
            // Strongest a third from either end; black and white stay.
            let bent = v.clamp(0.0, 1.0);
            v += color.shadows * 1.6 * bent * (1.0 - bent) * (1.0 - bent);
            v += color.highlights * 1.6 * bent * bent * (1.0 - bent);
            v *= 1.0 + color.temperature * warmth;
            v *= 1.0 + color.tint * tint;
            v = v.clamp(0.0, 1.0);
            (v * (1.0 - color.fade * 0.35) + color.fade * 0.18).clamp(0.0, 1.0) * 255.0
        })
    };
    let tables = [table(-0.3, 0.12), table(0.04, -0.25), table(0.25, 0.12)];
    let saturation = 1.0 + color.saturation * if color.saturation > 0.0 { 1.2 } else { 1.0 };
    let turn = match color.hue {
        0.0 => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        hue => hue_matrix(hue * std::f32::consts::PI),
    };
    // The rest adds up what each channel brings to every other: for each
    // value of blue, green and red, its part in the new blue, green, red
    // and brightness, in 2^16ths.
    const LUMA: [f32; 3] = [0.114, 0.587, 0.299];
    let parts: Vec<[i32; 4]> = (0..3 * 256)
        .map(|index| {
            let (from, value) = (index / 256, tables[index / 256][index % 256]);
            let luma: f32 = (0..3).map(|to| LUMA[to] * turn[to][from]).sum();
            std::array::from_fn(|to| {
                let part = if to == 3 { luma } else { luma + (turn[to][from] - luma) * saturation };
                (value * part * 65536.0).round() as i32
            })
        })
        .collect();
    let toned = (grade.shadows, grade.highlights) != Default::default();
    let tones: Vec<[i32; 3]> = (0..256)
        .map(|value| {
            let v = value as f32 / 255.0;
            let tone = |shadow: i16, highlight: i16| {
                ((shadow as f32 * (1.0 - v) * (1.0 - v) + highlight as f32 * v * v) * 65536.0) as i32
            };
            let (dark, light) = (grade.shadows, grade.highlights);
            [tone(dark.2, light.2), tone(dark.1, light.1), tone(dark.0, light.0)]
        })
        .collect();
    // How much light is left at each distance from the middle, squared.
    let shades: Vec<u64> = (0..=2048)
        .map(|far| {
            let far = far as f32 / 2048.0;
            ((1.0 - color.vignette * 0.85 * far * far.sqrt()) * 65536.0) as u64
        })
        .collect();
    let far = |size: usize| -> Vec<usize> {
        (0..size).map(|at| (((at as f32 + 0.5) / size as f32 * 2.0 - 1.0).powi(2) * 1024.0) as usize).collect()
    };
    let (columns, lines) = (far(width), far(height));
    let strength = (strength.min(1.0) * 256.0).round() as i32;
    for_rows(bgra, row, |y, pixels| {
        for (x, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let alpha = pixel[3] as usize;
            if alpha == 0 {
                continue;
            }
            let straight = |value: u8| {
                if alpha == 255 { value as usize } else { (value as usize * 255 / alpha).min(255) }
            };
            let (blue, green, red) =
                (parts[straight(pixel[0])], parts[256 + straight(pixel[1])], parts[512 + straight(pixel[2])]);
            let mut after: [i32; 4] = std::array::from_fn(|c| blue[c] + green[c] + red[c]);
            if toned {
                let tone = tones[(after[3] >> 16).clamp(0, 255) as usize];
                for (value, tone) in after.iter_mut().zip(tone) {
                    *value += tone;
                }
            }
            let shade = if color.vignette > 0.0 { shades[columns[x] + lines[y]] } else { 65536 };
            for (out, value) in pixel.iter_mut().zip(after).take(3) {
                let mut value = value.clamp(0, 255 << 16) as u64;
                if shade != 65536 {
                    value = (value * shade) >> 16;
                }
                if alpha != 255 {
                    value = value * alpha as u64 / 255;
                }
                let value = ((value + (1 << 15)) >> 16) as i32;
                *out = (*out as i32 + (((value - *out as i32) * strength + 128) >> 8)) as u8;
            }
        }
    });
}

/// What each of blue, green and red becomes of the three when hues turn by
/// `angle`, keeping grays and brightness.
fn hue_matrix(angle: f32) -> [[f32; 3]; 3] {
    let (sin, cos) = (-angle).sin_cos();
    let turn = |own: f32, cos_part: f32, sin_part: f32| own + cos * cos_part + sin * sin_part;
    [
        [turn(0.114, 0.886, -0.203), turn(0.587, -0.587, -1.047), turn(0.299, -0.299, 1.25)],
        [turn(0.114, -0.114, 0.292), turn(0.587, 0.413, 0.036), turn(0.299, -0.299, -0.328)],
        [turn(0.114, -0.114, -0.497), turn(0.587, -0.587, 0.329), turn(0.299, 0.701, 0.168)],
    ]
}

fn remove_background(key: ChromaKey, pixels: &mut [u8]) {
    // How far the screen color must stand above the others to be cut:
    // fully past `cut`, softly from half of it for clean hair and edges.
    let cut = 110.0 - key.strength * 90.0;
    for pixel in pixels.chunks_exact_mut(4) {
        let (b, g, r) = (pixel[0] as f32, pixel[1] as f32, pixel[2] as f32);
        let (screen, others, channel) = match key.color {
            KeyColor::Green => (g, b.max(r), 1),
            KeyColor::Blue => (b, g.max(r), 0),
        };
        let excess = screen - others;
        if excess <= 0.0 {
            continue;
        }
        let keep = 1.0 - ((excess - cut * 0.5) / (cut * 0.5)).clamp(0.0, 1.0);
        // The screen's glow on the subject goes with it.
        if excess > cut * 0.25 {
            pixel[channel] = others as u8;
        }
        if keep < 1.0 {
            for value in pixel.iter_mut() {
                *value = (*value as f32 * keep).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(look: Look, pixel: [u8; 4]) -> [u8; 4] {
        let mut data = pixel.to_vec();
        apply(&look, &mut data, 1);
        data.try_into().unwrap()
    }

    fn colored(color: ColorAdjust) -> Look {
        Look { color, ..Look::default() }
    }

    #[test]
    fn no_settings_change_nothing() {
        assert_eq!(after(Look::default(), [12, 34, 56, 255]), [12, 34, 56, 255]);
        assert!(Look { rotation: 360.0, ..Look::default() }.clamped().in_place());
    }

    #[test]
    fn colors_move_the_way_their_names_say() {
        let pixel = [100, 120, 160, 255];
        let gray = after(colored(ColorAdjust { saturation: -1.0, ..Default::default() }), pixel);
        assert!(gray[0] == gray[1] && gray[1] == gray[2], "{gray:?}");
        let bright = after(colored(ColorAdjust { brightness: 0.5, ..Default::default() }), pixel);
        assert!((0..3).all(|c| bright[c] > pixel[c]));
        let warm = after(colored(ColorAdjust { temperature: 0.8, ..Default::default() }), pixel);
        assert!(warm[2] > pixel[2] && warm[0] < pixel[0]);
        let contrast = ColorAdjust { contrast: 0.8, ..Default::default() };
        assert!(after(colored(contrast), [40, 40, 40, 255])[0] < 40);
        assert!(after(colored(contrast), [210, 210, 210, 255])[0] > 210);
    }

    #[test]
    fn a_green_screen_goes_and_the_subject_stays() {
        let look = Look { key: Some(ChromaKey { color: KeyColor::Green, strength: 0.5 }), ..Look::default() };
        assert_eq!(after(look, [40, 220, 40, 255]), [0, 0, 0, 0]);
        let skin = [120, 150, 210, 255];
        assert_eq!(after(look, skin), skin);
        assert_eq!(after(look, [255, 255, 255, 255]), [255; 4]);
        assert_eq!(after(look, [220, 60, 40, 255]), [220, 60, 40, 255], "blue isn't green");
    }

    #[test]
    fn a_vignette_darkens_the_corners_only() {
        let look = colored(ColorAdjust { vignette: 1.0, ..Default::default() });
        let mut data = [200u8, 200, 200, 255].repeat(300 * 300);
        apply(&look, &mut data, 300);
        assert!(data[0] < 80);
        assert!(data[(150 * 300 + 150) * 4] >= 199);
    }

    #[test]
    fn hue_tone_and_tint_move_the_right_way() {
        let red = [0, 0, 255, 255];
        let turned = after(colored(ColorAdjust { hue: 2.0 / 3.0, ..Default::default() }), red);
        assert!(turned[1] > 90 && turned[2] == 0, "a third around: green, {turned:?}");
        let gray = [120, 120, 120, 255];
        for hue in [-1.0, 0.3, 1.0] {
            let same = after(colored(ColorAdjust { hue, ..Default::default() }), gray);
            assert!(same[..3].iter().all(|c| c.abs_diff(120) <= 1), "grays stay: {same:?}");
        }
        let at = |color, value| after(colored(color), [value, value, value, 255])[1];
        let shadows = ColorAdjust { shadows: 1.0, ..Default::default() };
        let highlights = ColorAdjust { highlights: -1.0, ..Default::default() };
        assert!(at(shadows, 60) > 95 && at(shadows, 235) < 239 && at(shadows, 0) == 0);
        assert!(at(highlights, 190) < 160 && at(highlights, 20) > 17 && at(highlights, 255) == 255);
        let tinted = after(colored(ColorAdjust { tint: 1.0, ..Default::default() }), gray);
        assert!(tinted[1] < 100 && tinted[0] > 125 && tinted[2] > 125);
    }

    #[test]
    fn filters_differ_and_blend_to_the_original() {
        let pixel = [90, 140, 180, 255];
        let filtered = |kind, strength| after(Look { filter: Some(Filter { kind, strength }), ..Look::default() }, pixel);
        let mut seen = Vec::new();
        for kind in FilterKind::ALL {
            let (full, half) = (filtered(kind, 1.0), filtered(kind, 0.5));
            assert_eq!(filtered(kind, 0.0), pixel);
            assert!(!seen.contains(&full) && full != pixel, "{kind:?}");
            for c in 0..3 {
                let middle = (full[c] as f32 + pixel[c] as f32) / 2.0;
                assert!((half[c] as f32 - middle).abs() <= 1.0, "{kind:?}: {half:?}");
            }
            seen.push(full);
        }
        // The first ones are the old presets, exactly.
        for (kind, (name, color)) in FilterKind::ALL.into_iter().zip(&FILTERS[1..]) {
            assert_eq!(kind.label(), *name);
            assert_eq!(filtered(kind, 1.0), after(colored(*color), pixel));
        }
    }

    #[test]
    fn a_crop_always_leaves_something() {
        let look = Look { crop: Crop { left: 0.8, right: 0.9, top: -1.0, bottom: 2.0 }, ..Look::default() };
        let (wide, high) = look.clamped().crop.kept();
        assert!(wide >= Crop::MIN_LEFT - 1e-6 && high >= Crop::MIN_LEFT - 1e-6);
    }

    /// Projects from before keep their colors: this is how they were worked
    /// out then, one pixel at a time.
    #[test]
    fn old_color_settings_look_as_they_did() {
        fn before(color: ColorAdjust, pixel: [u8; 4]) -> [f32; 3] {
            let after = std::array::from_fn::<f32, 3, _>(|c| {
                let mut v = pixel[c] as f32 / 255.0 + color.brightness * 0.35;
                let gain = 1.0 + color.contrast * if color.contrast >= 0.0 { 1.2 } else { 0.7 };
                v = ((v - 0.5) * gain + 0.5) * (1.0 + color.temperature * [-0.3, 0.04, 0.25][c]);
                (v.clamp(0.0, 1.0) * (1.0 - color.fade * 0.35) + color.fade * 0.18).clamp(0.0, 1.0) * 255.0
            });
            let luma = 0.114 * after[0] + 0.587 * after[1] + 0.299 * after[2];
            let saturation = 1.0 + color.saturation * if color.saturation > 0.0 { 1.2 } else { 1.0 };
            // The only pixel of a picture is its middle: no vignette there.
            after.map(|value| (luma + (value - luma) * saturation).clamp(0.0, 255.0).round())
        }
        for (name, color) in FILTERS {
            for n in 0..500u32 {
                let [b, g, r, _] = n.wrapping_mul(2_654_435_761).to_le_bytes();
                let (now, then) = (after(colored(color), [b, g, r, 255]), before(color, [b, g, r, 255]));
                assert!((0..3).all(|c| (now[c] as f32 - then[c]).abs() <= 1.0), "{name}: {now:?} {then:?}");
            }
        }
    }
}
