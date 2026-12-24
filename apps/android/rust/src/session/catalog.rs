//! Every choice the engine offers, for the app's menus. Labels are English:
//! the app has its own translations by list and value
//! (res/values*/strings_engine.xml).

use editor::animation::{AnimationKind, LoopKind, MAX_ANIMATION, MIN_ANIMATION};
use editor::autocaption::{Language, Quality};
use editor::captions::{
    CAPTION_COLORS, CaptionPosition, MAX_FONT_SIZE, MAX_TEXT_SCALE, MIN_FONT_SIZE, MIN_TEXT_SCALE, MIN_WRAP_WIDTH,
};
use editor::cutout;
use editor::effects::EffectKind;
use editor::export::{
    AUDIO_BIT_RATES, ExportFormat, ExportQuality, FRAME_RATES, GIF_FRAME_RATES, GifSize, Resolution, VIDEO_BIT_RATES,
};
use editor::fonts::font_families;
use editor::keyframes::{Easing, Property};
use editor::look::{BlendMode, FilterKind, KeyColor, MAX_ZOOM, MIN_ZOOM};
use editor::mask::MaskShape;
use editor::shape::{MAX_SHAPE_SIDE, MAX_SHAPE_STROKE, MIN_SHAPE_SIDE, ShapeKind};
use editor::sound::{Equalizer, VoiceEffect};
use editor::text_animation::{MAX_MOTION, MIN_MOTION, TextLoop, TextMotion};
use editor::text_style::{CaptionTemplate, Highlight, TextAlign, TextPreset};
use editor::video_track::{Aspect, MAX_FADE, MAX_SPEED, MAX_TRANSITION, MAX_VOLUME, MIN_SPEED, TransitionKind};
use serde_json::{Value, json};

use super::command::named;
use super::state::changes;

fn choices<T: Copy + std::fmt::Debug>(all: &[T], label: impl Fn(T) -> &'static str) -> Vec<Value> {
    all.iter().map(|&value| json!({ "value": named(&value), "label": label(value) })).collect()
}

/// Reads the fonts and tries the encoders the first time: takes a moment.
pub(super) fn catalog() -> Value {
    let key_color = |color| match color {
        KeyColor::Green => "Green",
        KeyColor::Blue => "Blue",
    };
    let looks = TextPreset::ALL.map(|look| {
        json!({ "value": named(&look), "label": look.label(), "style": changes(&look.style()) })
    });
    let templates = CaptionTemplate::ALL.map(|template| {
        json!({ "value": named(&template), "label": template.label(), "style": changes(&template.style()) })
    });
    let fonts = font_families().iter().map(|font| json!({ "value": font.name(), "label": font.label() }));
    let aspects = Aspect::ALL.map(|aspect| {
        json!({ "value": aspect.label(), "label": aspect.label(), "hint": aspect.hint() })
    });
    let languages = Language::ALL.map(|language| json!({ "value": language.code_str(), "label": language.label() }));
    let qualities = Quality::ALL.map(|quality| {
        json!({
            "value": named(&quality), "label": quality.label(),
            "megabytes": quality.megabytes(), "downloaded": quality.is_downloaded(),
        })
    });
    let cutout_qualities = cutout::Quality::ALL.map(|quality| {
        json!({
            "value": named(&quality), "label": quality.label(),
            "megabytes": quality.megabytes(), "downloaded": quality.is_ready(),
        })
    });
    let formats = ExportFormat::ALL.into_iter().filter(|format| format.is_available()).map(|format| {
        json!({
            "value": named(&format), "label": format.label(), "extension": format.extension(),
            "has_sound": format.has_sound(), "has_picture": format.has_picture(),
        })
    });
    json!({
        "transitions": choices(&TransitionKind::ALL, TransitionKind::label),
        "blend_modes": choices(&BlendMode::ALL, BlendMode::label),
        "masks": choices(&MaskShape::ALL, MaskShape::label),
        "filters": choices(&FilterKind::ALL, FilterKind::label),
        "key_colors": choices(&[KeyColor::Green, KeyColor::Blue], key_color),
        "effects": choices(&EffectKind::ALL, EffectKind::label),
        "animations": choices(&AnimationKind::ALL, AnimationKind::label),
        "loops": choices(&LoopKind::ALL, LoopKind::label),
        "equalizers": choices(&Equalizer::ALL, Equalizer::label),
        "voices": choices(&VoiceEffect::ALL, VoiceEffect::label),
        "properties": choices(&Property::ALL, Property::label),
        "easings": choices(&Easing::ALL, Easing::label),
        "shapes": choices(&ShapeKind::ALL, ShapeKind::label),
        "text_looks": looks,
        "caption_templates": templates,
        "highlights": choices(&Highlight::ALL, Highlight::label),
        "text_motions": choices(&TextMotion::ALL, TextMotion::label),
        "text_loops": choices(&TextLoop::ALL, TextLoop::label),
        "aligns": choices(&TextAlign::ALL, TextAlign::label),
        "positions": choices(&CaptionPosition::ALL, CaptionPosition::label),
        "fonts": fonts.collect::<Vec<_>>(),
        "aspects": aspects,
        "languages": languages.to_vec(),
        "caption_qualities": qualities,
        "cutout_qualities": cutout_qualities,
        "formats": formats.collect::<Vec<_>>(),
        "resolutions": choices(&Resolution::ALL, Resolution::label),
        "export_qualities": choices(&ExportQuality::ALL, ExportQuality::label),
        "frame_rates": FRAME_RATES,
        "gif_sizes": choices(&GifSize::ALL, GifSize::label),
        "gif_frame_rates": GIF_FRAME_RATES,
        "video_bit_rates": VIDEO_BIT_RATES,
        "audio_bit_rates": AUDIO_BIT_RATES,
        "text_colors": CAPTION_COLORS,
        "limits": {
            "speed": [MIN_SPEED, MAX_SPEED],
            "volume": [0.0, MAX_VOLUME],
            "fade": [0.0, MAX_FADE],
            "transition": [0.1, MAX_TRANSITION],
            "zoom": [MIN_ZOOM, MAX_ZOOM],
            "cutout_edge": [-1.0, 1.0],
            "cutout_softness": [0.0, 1.0],
            "animation": [MIN_ANIMATION, MAX_ANIMATION],
            "overlay_scale": [0.1, 1.0],
            "font_size": [MIN_FONT_SIZE, MAX_FONT_SIZE],
            "text_scale": [MIN_TEXT_SCALE, MAX_TEXT_SCALE],
            "wrap_width": [MIN_WRAP_WIDTH, 1.0],
            "letter_spacing": [-0.2, 2.0],
            "line_spacing": [0.5, 3.0],
            "stroke_width": [0.0, 0.3],
            "background_padding": [0.0, 2.0],
            "text_motion": [MIN_MOTION, MAX_MOTION],
            "shape_side": [MIN_SHAPE_SIDE, MAX_SHAPE_SIDE],
            "shape_stroke": [0.0, MAX_SHAPE_STROKE],
        },
    })
}
