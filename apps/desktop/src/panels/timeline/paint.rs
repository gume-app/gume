//! Draws the timeline: one canvas, so hundreds of clips cost little.

use gpui::{
    App, Bounds, ContentMask, Corners, Hsla, Path, PathBuilder, Pixels, Point, SharedString, TextRun,
    TransformationMatrix, Window, bounds, fill, font, pattern_slash, point, px, quad, size, transparent_black,
};

use super::scene::{Block, Rect, Wave};
use super::view::{FADE_Y, HANDLE, NAME_HEIGHT, RULER_HEIGHT, TEXT_LINE, Ticks, View, clock, ticks};
use crate::assets::{FONT, Icon};
use crate::theme::SemanticColors;

const RADIUS: f32 = 5.;
const WAVE_STEP: f32 = 2.;
/// Narrower than this there is only room for a color.
const SLIVER: f32 = 6.;
/// Narrower than this the handles would cover the clip.
const WITH_HANDLES: f32 = 44.;

/// Everything to draw, back to front. Rectangles are in pixels from the
/// left of the tracks and from under the ruler.
pub(super) struct Scene {
    pub view: View,
    pub colors: SemanticColors,
    pub frame_rate: f64,
    /// The backgrounds of the rows.
    pub rows: Vec<Rect>,
    pub blocks: Vec<Block>,
    /// Transitions, over the cuts.
    pub bands: Vec<(Rect, bool)>,
    /// Pauses about to be cut, from x to x, and whether one stays.
    pub pauses: Vec<(f32, f32, bool)>,
    /// Clips on their way to another place.
    pub ghosts: Vec<Block>,
    /// Where a clip goes between those of the main track: x, y, height.
    pub insert: Option<(f32, f32, f32)>,
    /// Where a new track opens.
    pub new_track: Option<f32>,
    /// The clip an effect goes on.
    pub highlight: Option<Rect>,
    pub marquee: Option<Rect>,
    pub snap: Option<f32>,
    /// The stretch marked for export.
    pub range: Option<(f32, f32)>,
    pub playhead: f32,
    /// The mouse, when nothing is dragged, and its time.
    pub hover: Option<(f32, SharedString)>,
    /// Beside the mouse while dragging.
    pub note: Option<(f32, f32, SharedString)>,
    pub across: Option<(f32, f32)>,
    pub down: Option<(f32, f32)>,
}

struct Painter<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    /// Where (0, 0) is in the window.
    origin: Point<Pixels>,
    view: View,
    colors: SemanticColors,
}

pub(super) fn paint(scene: Scene, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let origin = point(area.origin.x, area.origin.y + px(RULER_HEIGHT));
    let tracks = Bounds::new(origin, size(area.size.width, area.size.height - px(RULER_HEIGHT)));
    let mut painter = Painter {
        window,
        cx,
        origin,
        view: scene.view,
        colors: scene.colors,
    };
    painter.masked(area, |painter| {
        painter.masked(tracks, |painter| painter.tracks(&scene));
        painter.ruler(&scene);
        painter.lines(&scene);
    });
}

impl Painter<'_> {
    fn masked(&mut self, bounds: Bounds<Pixels>, draw: impl FnOnce(&mut Painter)) {
        let (cx, origin, view, colors) = (&mut *self.cx, self.origin, self.view, self.colors);
        self.window.with_content_mask(Some(ContentMask { bounds }), |window| {
            draw(&mut Painter {
                window,
                cx,
                origin,
                view,
                colors,
            })
        });
    }

    fn place(&self, rect: Rect) -> Bounds<Pixels> {
        bounds(
            point(self.origin.x + px(rect.x), self.origin.y + px(rect.y)),
            size(px(rect.width), px(rect.height)),
        )
    }

    fn fill(&mut self, rect: Rect, radius: f32, color: impl Into<gpui::Background>) {
        let shape = fill(self.place(rect), color).corner_radii(px(radius));
        self.window.paint_quad(shape);
    }

    fn outline(&mut self, rect: Rect, radius: f32, width: f32, color: Hsla) {
        let shape = quad(
            self.place(rect),
            px(radius),
            transparent_black(),
            px(width),
            color,
            Default::default(),
        );
        self.window.paint_quad(shape);
    }

    fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, color: Hsla) {
        let at = self.place(Rect::new(x, y, size, size));
        let _ = self
            .window
            .paint_svg(at, icon.path().into(), TransformationMatrix::unit(), color, self.cx);
    }

    /// Writes one line, ending in "…" when it is wider than `room`. `y` is
    /// its middle. Returns how wide it is.
    fn text(&mut self, text: &str, x: f32, y: f32, points: f32, color: Hsla, room: f32) -> f32 {
        if room < points || text.is_empty() {
            return 0.0;
        }
        let run = TextRun {
            len: text.len(),
            font: font(FONT),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut runs = vec![run];
        let system = self.window.text_system().clone();
        let mut wrapper = system.line_wrapper(font(FONT), px(points));
        let shown = wrapper.truncate_line(text.to_string().into(), px(room), "…", &mut runs);
        let line = system.shape_line(shown, px(points), &runs, None);
        let height = points * 1.4;
        let at = point(self.origin.x + px(x), self.origin.y + px(y - height / 2.0));
        let _ = line.paint(at, px(height), self.window, self.cx);
        line.width / px(1.0)
    }

    fn tracks(&mut self, scene: &Scene) {
        let colors = self.colors;
        for row in &scene.rows {
            self.fill(*row, RADIUS, colors.muted.opacity(0.45));
        }
        // What is selected goes over its neighbours.
        for selected in [false, true] {
            // Slivers that touch are drawn as one.
            let mut run: Option<(Rect, Hsla)> = None;
            for block in scene.blocks.iter().filter(|block| block.selected == selected) {
                let Rect { x, y, width, height } = block.rect;
                if width >= SLIVER {
                    self.block(block);
                    continue;
                }
                let color = if selected { colors.foreground } else { block.color };
                match &mut run {
                    Some((rect, same)) if *same == color && rect.y == y && x - rect.x - rect.width < 1.0 => {
                        rect.width = rect.width.max(x + width - rect.x)
                    }
                    _ => {
                        if let Some((rect, color)) = run.replace((Rect::new(x, y, width, height), color)) {
                            self.fill(rect, 1.0, color);
                        }
                    }
                }
            }
            if let Some((rect, color)) = run {
                self.fill(rect, 1.0, color);
            }
        }
        for (band, selected) in &scene.bands {
            self.fill(*band, 3.0, gpui::white().opacity(if *selected { 0.5 } else { 0.3 }));
            if *selected {
                self.outline(*band, 3.0, 1.5, colors.foreground);
            }
        }
        for (from, to, kept) in &scene.pauses {
            let rect = Rect::new(*from, 0.0, to - from, self.view.height);
            if *kept {
                self.outline(rect, 2.0, 1.0, colors.foreground.opacity(0.4));
            } else {
                self.fill(rect, 2.0, colors.destructive.opacity(0.45));
            }
        }
        for x in scene.range.iter().flat_map(|(from, to)| [*from, *to]) {
            self.fill(
                Rect::new(x, 0.0, 1.0, self.view.height),
                0.0,
                colors.muted_foreground.opacity(0.5),
            );
        }
        if let Some(rect) = scene.highlight {
            self.outline(rect, RADIUS, 2.0, colors.primary);
            self.fill(rect, RADIUS, colors.primary.opacity(0.15));
        }
        if let Some(y) = scene.new_track {
            self.fill(Rect::new(0.0, y - 1.0, self.view.width, 2.0), 0.0, colors.primary);
        }
        for ghost in &scene.ghosts {
            self.block(ghost);
            self.outline(ghost.rect, RADIUS, 1.5, colors.primary);
        }
        if let Some((x, y, height)) = scene.insert {
            self.fill(Rect::new(x - 1.5, y - 3.0, 3.0, height + 6.0), 1.5, colors.primary);
        }
        if let Some(rect) = scene.marquee {
            self.fill(rect, 2.0, colors.primary.opacity(0.12));
            self.outline(rect, 2.0, 1.0, colors.primary);
        }
        let bar = colors.muted_foreground.opacity(0.45);
        if let Some((from, to)) = scene.across {
            self.fill(
                Rect::new(from + 2.0, self.view.height - 6.0, to - from - 4.0, 4.0),
                2.0,
                bar,
            );
        }
        if let Some((from, to)) = scene.down {
            self.fill(
                Rect::new(self.view.width - 6.0, from + 2.0, 4.0, to - from - 4.0),
                2.0,
                bar,
            );
        }
    }

    fn block(&mut self, block: &Block) {
        let Rect { x, y, width, height } = block.rect;
        let white = gpui::white();
        let radius = RADIUS.min(width / 2.0);
        // Only what is on screen: a long clip can be very wide up close.
        let (left, right) = (x.max(-12.0), (x + width).min(self.view.width + 12.0));
        let seen = Rect::new(left, y, (right - left).max(0.0), height);
        self.fill(seen, radius, block.color);
        self.masked(self.place(seen), |painter| {
            painter.masked(
                painter.place(Rect::new(x, block.pictures_y.0, width, block.pictures_y.1)),
                |painter| {
                    for (at, wide, picture) in &block.pictures {
                        let place = painter.place(Rect::new(*at, block.pictures_y.0, *wide, block.pictures_y.1));
                        let _ = painter
                            .window
                            .paint_image(place, Corners::default(), picture.clone(), 0, false);
                    }
                },
            );
            if let Some(wave) = &block.wave {
                painter.wave(wave);
            }
            painter.fades(block);
            painter.name(block);
            for at in block
                .beats
                .iter()
                .map(|at| x + at)
                .filter(|at| (left..right).contains(at))
            {
                painter.fill(
                    Rect::new(at - 1.5, y + height - 5.0, 3.0, 3.0),
                    1.5,
                    gpui::rgb(0xFFD60A),
                );
            }
            for (at, picked) in block.keys.iter().filter(|(at, _)| (left..right).contains(&(x + at))) {
                let size = if *picked { 13.0 } else { 10.0 };
                let color = if *picked { painter.colors.primary } else { white };
                let (at_x, at_y) = (x + at - size / 2.0, block.key_y - size / 2.0);
                painter.icon(
                    Icon::DiamondFill,
                    at_x - 1.0,
                    at_y - 1.0,
                    size + 2.0,
                    gpui::black().opacity(0.6),
                );
                painter.icon(Icon::DiamondFill, at_x, at_y, size, color);
            }
        });
        if block.missing {
            self.fill(seen, radius, self.colors.destructive.opacity(0.35));
        }
        if block.locked {
            self.fill(seen, radius, pattern_slash(gpui::black().opacity(0.35), 3.0, 9.0));
        }
        if block.faded {
            self.fill(seen, radius, self.colors.card.opacity(0.6));
        }
        if block.selected {
            self.outline(seen, radius, 2.0, self.colors.foreground);
        }
        if block.handles && width >= WITH_HANDLES {
            let color = self.colors.foreground;
            for (at, start) in [(x, true), (x + width - HANDLE, false)] {
                let corners = Corners {
                    top_left: px(if start { RADIUS } else { 0.0 }),
                    bottom_left: px(if start { RADIUS } else { 0.0 }),
                    top_right: px(if start { 0.0 } else { RADIUS }),
                    bottom_right: px(if start { 0.0 } else { RADIUS }),
                };
                let handle = fill(self.place(Rect::new(at, y, HANDLE, height)), color).corner_radii(corners);
                self.window.paint_quad(handle);
                let grip = Rect::new(at + HANDLE / 2.0 - 1.0, y + height / 2.0 - 5.0, 2.0, 10.0);
                self.fill(grip, 1.0, self.colors.card.opacity(0.8));
            }
        }
        if let Some(handles) = block.fade_handles {
            for at in handles {
                let dot = Rect::new(x + at - 4.5, y + FADE_Y - 4.5, 9.0, 9.0);
                self.fill(dot, 4.5, white);
                self.outline(dot, 4.5, 1.5, gpui::black().opacity(0.6));
            }
        }
    }

    /// The badges and the name, which stays in sight when its clip begins
    /// left of the view.
    fn name(&mut self, block: &Block) {
        let Rect { x, y, width, height } = block.rect;
        let inset = if block.handles && width >= WITH_HANDLES {
            HANDLE + 4.0
        } else {
            6.0
        };
        let mut at = (x + inset).max(4.0);
        let end = (x + width - inset + 2.0).min(self.view.width);
        let middle = y + if height > TEXT_LINE {
            NAME_HEIGHT / 2.0
        } else {
            height / 2.0
        };
        let white = gpui::white();
        if block.missing && end - at > 14.0 {
            self.icon(Icon::TriangleAlert, at, middle - 5.5, 11.0, white);
            at += 15.0;
        }
        for (icon, text) in &block.badges {
            if end - at < 14.0 {
                return;
            }
            self.icon(*icon, at, middle - 5.5, 11.0, white);
            at += 13.0;
            if !text.is_empty() {
                at += self.text(text, at, middle, 10.0, white, end - at) + 2.0;
            }
            at += 2.0;
        }
        self.text(&block.label, at, middle, 11.0, white, end - at);
    }

    fn wave(&mut self, wave: &Wave) {
        let Rect { x, y, width, height } = wave.rect;
        let color = gpui::white().opacity(if wave.half { 0.6 } else { 0.55 });
        // Counted from the clip's start, so it doesn't shimmer on scrolling.
        let first = (-x / WAVE_STEP).floor().max(0.0) as usize;
        let last = ((width.min(self.view.width - x)) / WAVE_STEP).ceil().max(0.0) as usize;
        // Where the outline is at each step, above and below.
        let edge = |column: usize| {
            let from = column as f32 * WAVE_STEP;
            let bar = (wave.level(from, from + WAVE_STEP, self.view.scale) * height).max(1.0);
            let top = if wave.half {
                y + height - bar
            } else {
                y + (height - bar) / 2.0
            };
            let at = |y: f32| point(self.origin.x + px(x + from), self.origin.y + px(y));
            (at(top), at(top + bar))
        };
        if last <= first {
            return;
        }
        // One shape: with a rectangle each, every one costs more than the
        // one before it.
        let mut before = edge(first);
        let mut path = Path::new(before.0);
        let inside = (point(0.0, 1.0), point(0.0, 1.0), point(0.0, 1.0));
        for column in first + 1..=last {
            let now = edge(column);
            path.push_triangle((before.0, now.0, before.1), inside);
            path.push_triangle((before.1, now.0, now.1), inside);
            before = now;
        }
        self.window.paint_path(path, color);
    }

    /// Darkens where the sound comes in or goes out.
    fn fades(&mut self, block: &Block) {
        let Rect { x, y, height, .. } = block.rect;
        let (top, bottom) = (y + NAME_HEIGHT, y + height);
        let [(start, fade_in), (end, fade_out)] = block.fades;
        let ends = [(x + start, fade_in), (x + end, -fade_out)];
        for (from, long) in ends.into_iter().filter(|(_, long)| long.abs() > 2.0) {
            let at = |x: f32, y: f32| point(self.origin.x + px(x), self.origin.y + px(y));
            let mut path = PathBuilder::fill();
            path.move_to(at(from, top));
            path.line_to(at(from + long, top));
            path.line_to(at(from, bottom));
            path.close();
            if let Ok(path) = path.build() {
                self.window.paint_path(path, gpui::black().opacity(0.45));
            }
        }
    }

    fn ruler(&mut self, scene: &Scene) {
        let (view, colors) = (self.view, self.colors);
        let ruler = Rect::new(0.0, -RULER_HEIGHT, view.width, RULER_HEIGHT);
        self.fill(ruler, 0.0, colors.card);
        let line = colors.muted_foreground;
        self.fill(Rect::new(0.0, -1.0, view.width, 1.0), 0.0, colors.border);
        if let Some((from, to)) = scene.range {
            let (left, right) = (from.max(0.0), to.min(view.width));
            if right > left {
                self.fill(
                    Rect::new(left, -8.0, right - left, 7.0),
                    0.0,
                    colors.primary.opacity(0.35),
                );
            }
            for (x, start) in [(from, true), (to, false)] {
                let flag = if start { x } else { x - 6.0 };
                self.fill(Rect::new(flag, -13.0, 6.0, 12.0), 2.0, colors.primary);
            }
        }
        let (big, small, unit) = match ticks(view.scale, scene.frame_rate) {
            Ticks::Frames(big, small) => (big, small, 1.0 / scene.frame_rate),
            Ticks::Seconds(big, small) => (big, small, 1.0),
        };
        let second = scene.frame_rate.round().max(1.0) as u64;
        let frames = unit < 1.0;
        // One big step early, for a number that begins left of the view.
        let step = u64::from(small);
        let mut at = (((view.left / unit) as u64 / u64::from(big)).saturating_sub(1)) * u64::from(big);
        while view.x(at as f64 * unit) < view.width {
            let x = view.x(at as f64 * unit);
            let named = at % u64::from(big) == 0;
            let tall = if named { 9.0 } else { 5.0 };
            self.fill(
                Rect::new(x, -tall - 1.0, 1.0, tall),
                0.0,
                line.opacity(if named { 0.7 } else { 0.35 }),
            );
            if named {
                let label = match (frames, at % second) {
                    (false, _) => clock(at),
                    (true, 0) => clock(at / second),
                    (true, frame) => format!("{frame}f"),
                };
                self.text(&label, x + 4.0, -RULER_HEIGHT + 9.0, 10.0, line, 80.0);
            }
            at += step;
        }
    }

    /// What runs over the ruler and all the tracks.
    fn lines(&mut self, scene: &Scene) {
        let (view, colors) = (self.view, self.colors);
        let full = view.height + RULER_HEIGHT;
        if let Some((x, time)) = &scene.hover {
            self.fill(
                Rect::new(*x, -RULER_HEIGHT, 1.0, full),
                0.0,
                colors.muted_foreground.opacity(0.5),
            );
            if !time.is_empty() {
                self.tag(*x + 5.0, -RULER_HEIGHT + 9.0, time);
            }
        }
        if let Some(x) = scene.snap {
            self.fill(Rect::new(x - 0.5, 0.0, 1.5, view.height), 0.0, colors.primary);
        }
        let x = scene.playhead;
        if (-8.0..view.width + 8.0).contains(&x) {
            self.fill(
                Rect::new(x - 0.75, -RULER_HEIGHT + 8.0, 1.5, full),
                0.0,
                colors.foreground,
            );
            let at = |dx: f32, y: f32| point(self.origin.x + px(x + dx), self.origin.y + px(y - RULER_HEIGHT));
            let mut head = PathBuilder::fill();
            head.move_to(at(-6.0, 3.0));
            head.line_to(at(6.0, 3.0));
            head.line_to(at(6.0, 11.0));
            head.line_to(at(0.0, 18.0));
            head.line_to(at(-6.0, 11.0));
            head.close();
            if let Ok(head) = head.build() {
                self.window.paint_path(head, colors.foreground);
            }
        }
        if let Some((x, y, text)) = &scene.note {
            // Under the pointer: clips have their names at the top.
            self.tag(*x + 14.0, (*y + 22.0).min(self.view.height - 10.0), text);
        }
    }

    /// A few words on a small label; `y` is its middle.
    fn tag(&mut self, x: f32, y: f32, text: &str) {
        let colors = self.colors;
        // About as wide as its text: digits, mostly.
        let width = text.chars().count() as f32 * 6.2 + 10.0;
        let x = x.min(self.view.width - width - 2.0);
        let rect = Rect::new(x, y - 8.5, width, 17.0);
        self.fill(rect, 4.0, colors.popover);
        self.outline(rect, 4.0, 1.0, colors.border);
        self.text(text, x + 5.0, y, 10.5, colors.popover_foreground, width);
    }
}
