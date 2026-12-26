//! Builds a timeline frame from decoded video: each source fit and
//! centered on black, and during a transition the two blended. The preview
//! and the export both use this, so they show the same picture.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use media::{IdleDecoder, VideoDecoder, VideoFrame};

use crate::ahead::{AHEAD, Ahead, Moment, Next, QUICK, STEPS, Stretch, overlay_side};
use crate::cutout::{self, Found, Looks, Mattes, Small};
use crate::look::{BlendMode, Crop, Look, apply};
use crate::mask::{Mask, cut_out};
use crate::pixels::{Pixels, blur, for_rows, lerp, pixel, resample, shrink, spread};
use crate::video_track::{Background, FramePlan, FrameSource, Overlay, TransitionKind};

/// Playing goes on from one moment to another this many seconds later, even
/// if less time went by.
const JUMP: f64 = 0.25;
/// Pixels of a canvas from which on exports keep fewer of them.
const LARGE: u32 = 2560 * 1440;

/// How long `Decoders::render_soon` waits for a file: about a frame.
const PATIENCE: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_millis(20) };

/// Draws the timeline's pictures, keeping what the next may need.
pub struct Decoders {
    size: Size,
    upscale: bool,
    /// `None` while `ahead` has them.
    parts: Option<Parts>,
    ahead: Option<Ahead>,
    /// The last picture `play` gave, and its place on the timeline.
    played: Option<Played>,
    /// How long drawing one takes when playing.
    taking: Duration,
    /// Why a background could not be removed, until someone asks.
    trouble: Option<String>,
    #[cfg(test)]
    said: Option<f64>,
}

struct Played {
    /// The timeline second it begins at.
    time: f64,
    moment: Arc<Moment>,
    canvas: Vec<u8>,
    /// What was to be shown when `play` was last asked, and when that was.
    asked: (f64, Instant),
}

/// What the steps of the work need, each its own.
pub(crate) struct Parts {
    pub files: Files,
    pub mattes: Mattes,
    pub cutter: Cutter,
}

/// Open decoders, one per file and side of a transition (so a transition
/// within one file doesn't seek back and forth). With `IdleDecoder`s they are
/// on their way to another thread.
pub(crate) struct Files<Decoder = VideoDecoder> {
    size: Size,
    upscale: bool,
    open: HashMap<DecoderKey, Decoder>,
    /// Photos scaled for the size before this one: a preview goes back and
    /// forth between two, and reading a photo again takes long.
    parked: (Size, HashMap<DecoderKey, Decoder>),
    /// How many pictures decoders keep to go back to.
    keeps: usize,
    /// Whether they get ready to go back by themselves.
    turns_back: bool,
    /// How long to wait for the very picture, if not for as long as it takes,
    /// and whether the last ones had another in its place.
    patience: Option<Duration>,
    rough: bool,
    /// Those the last picture took.
    lately: Vec<DecoderKey>,
    pub looks: Looks,
}

/// A source's picture as it is in the file.
pub(crate) struct Taken {
    pub frame: Option<VideoFrame>,
    /// What of it finding the people takes.
    pub small: Option<Small>,
    /// And of those only looked at to steady it.
    pub before: Vec<Small>,
}

/// Cuts pictures out and does everything else to them.
pub(crate) struct Cutter {
    size: Size,
    upscale: bool,
    /// The last mask drawn for each side: they rarely change.
    masks: HashMap<u8, (Mask, (usize, usize), Vec<u8>)>,
    room: cutout::Room,
}

type Size = (u32, u32);

/// What `Decoders::settle` came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// The last picture was only near what was asked for: now that is there.
    Redraw,
    More,
    Done,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct DecoderKey {
    path: PathBuf,
    side: u8,
    fill: bool,
    reversed: bool,
    /// Decoded at up to twice the size, to stay sharp once cropped.
    double: bool,
}

/// A source's picture, ready to be placed.
pub(crate) struct Picture {
    frame: VideoFrame,
    /// How large it is on the canvas, before zoom.
    size: (f32, f32),
    /// The canvas behind it, unless that is black.
    behind: Option<Vec<u8>>,
}

impl Parts {
    fn new(size: Size, upscale: bool, mattes: Mattes) -> Self {
        let (open, parked) = (HashMap::new(), ((0, 0), HashMap::new()));
        let files = Files {
            size,
            upscale,
            open,
            parked,
            keeps: 0,
            turns_back: false,
            patience: None,
            rough: false,
            lately: Vec::new(),
            looks: mattes.looks(),
        };
        let cutter = Cutter { size, upscale, masks: HashMap::new(), room: cutout::Room::default() };
        Self { files, mattes, cutter }
    }
}

impl Decoders {
    pub fn new(size: (u32, u32), upscale: bool) -> Self {
        let parts = Some(Parts::new(size, upscale, Mattes::new(false)));
        Self {
            size,
            upscale,
            parts,
            ahead: None,
            played: None,
            taking: Duration::ZERO,
            trouble: None,
            #[cfg(test)]
            said: None,
        }
    }

    /// Removes backgrounds with the quality each clip asks for, for
    /// exports. Otherwise always with the fast one.
    pub fn with_chosen_cutouts(mut self) -> Self {
        self.parts = Some(Parts::new(self.size, self.upscale, Mattes::new(true)));
        self
    }

    /// Why a background is still there in a frame rendered since the last
    /// call, if one is.
    pub fn take_trouble(&mut self) -> Option<String> {
        self.trouble.take()
    }

    /// Everything back on this thread, with nothing under way.
    fn parts(&mut self) -> &mut Parts {
        if let Some(ahead) = self.ahead.take() {
            match ahead.end() {
                Ok(parts) => self.parts = Some(parts),
                // As if it had happened here.
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        // Not there only after such a panic.
        self.parts.get_or_insert_with(|| Parts::new(self.size, self.upscale, Mattes::new(false)))
    }

    /// Draws at another size from now on, keeping the files open.
    pub fn resize(&mut self, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        let parts = self.parts();
        parts.files.resize(size);
        parts.cutter.masks.clear();
        parts.cutter.size = size;
        self.played = None;
        self.size = size;
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// For previews moved through by hand: going back is as smooth as going
    /// on, at the cost of some memory while it lasts. Call `settle` between
    /// pictures.
    pub fn for_moving(mut self) -> Self {
        self.parts().files.turns_back = true;
        self
    }

    /// `render_with` for a preview that is `for_moving`: going back it
    /// doesn't wait for long, but gives the nearest picture there is.
    /// `settle` tells when to ask again.
    pub fn render_soon(&mut self, plan: &FramePlan, overlays: &[Overlay]) -> Vec<u8> {
        self.parts().files.patience = Some(PATIENCE);
        let canvas = self.render_with(plan, overlays);
        self.parts().files.patience = None;
        canvas
    }

    /// Whether the picture `render_soon` gave last is the one asked for.
    pub fn is_exact(&self) -> bool {
        self.parts.as_ref().is_none_or(|parts| !parts.files.rough)
    }

    /// While nobody waits for a picture: does a few milliseconds of the work
    /// that the next ones may take.
    pub fn settle(&mut self) -> Settle {
        // Those at work ahead have their own way.
        let Some(parts) = &mut self.parts else { return Settle::Done };
        let files = &mut parts.files;
        if files.rough && files.is_ready() {
            files.rough = false;
            return Settle::Redraw;
        }
        match (files.prepare(), files.rough) {
            (true, _) => Settle::More,
            // It went wrong: asked again, it starts over.
            (false, true) => {
                files.rough = false;
                Settle::Redraw
            }
            (false, false) => Settle::Done,
        }
    }

    /// The source's picture with everything done to it but its placement.
    fn picture(&mut self, source: &FrameSource, side: u8) -> Option<Picture> {
        let mut trouble = None;
        let parts = self.parts();
        let taken = parts.files.take(source, side, false);
        let found = parts.mattes.find(source, taken, &mut trouble);
        if trouble.is_some() {
            parts.files.looks = parts.mattes.looks();
        }
        let picture = parts.cutter.picture(source, side, found);
        self.trouble = trouble.or(self.trouble.take());
        picture
    }

    /// The finished frame: `plan` for the main track, then each overlay
    /// on top in order. BGRA at the decoders' size.
    pub fn render_with(&mut self, plan: &FramePlan, overlays: &[Overlay]) -> Vec<u8> {
        if self.parts().files.keeps > 0 {
            self.parts().files.keep_past(0);
        }
        self.draw(plan, overlays)
    }

    fn draw(&mut self, plan: &FramePlan, overlays: &[Overlay]) -> Vec<u8> {
        self.played = None;
        let files = &mut self.parts().files;
        files.lately.clear();
        files.rough = false;
        composed(self.size, plan, overlays, |source, side| self.picture(source, side))
    }

    /// The main track's frame for `plan`, BGRA at the decoders' size.
    pub fn render(&mut self, plan: &FramePlan) -> Vec<u8> {
        self.render_with(plan, &[])
    }

    /// The picture to show while playing, working on those after it in the
    /// meantime unless the device is quick enough without. It may be one
    /// from just before, on a device that can't keep up, but never one an
    /// edit has changed since.
    pub fn play(&mut self, stretch: &Stretch) -> &[u8] {
        let now = stretch.shows().0;
        let asked = (now, Instant::now());
        let before = self.played.as_ref().map(|played| played.time);
        let plays_on = self.played.as_mut().is_some_and(|played| {
            let (at, when) = std::mem::replace(&mut played.asked, asked);
            // A device that was busy asks for a later moment, but no later
            // than the time that went by.
            let went_by = when.elapsed().as_secs_f64();
            (0.0..=JUMP.max(went_by * 1.5)).contains(&(now - at))
                && stretch.still_has(played.time, &played.moment)
        });
        let before = before.filter(|_| plays_on);
        let next = match (&mut self.ahead, before) {
            (_, Some(time)) if time == now => Next::Wait,
            (Some(ahead), Some(_)) => ahead.next(stretch),
            _ => Next::None,
        };
        match (next, before) {
            (Next::Wait, Some(time)) => {
                if let Some(ahead) = &mut self.ahead {
                    ahead.ask_on(stretch, time, asked.1);
                }
            }
            (Next::Take(skip), Some(_)) => self.play_ahead(stretch, skip, asked),
            _ => {
                let moment = stretch.shows().1.clone();
                let canvas = self.draw(&moment.plan, &moment.overlays);
                let took = asked.1.elapsed();
                // On the average: some pictures take no time, and at first
                // the processor may still be slow from doing nothing.
                self.taking = if plays_on { (self.taking * 7 + took) / 8 } else { Duration::ZERO };
                let slow = self.taking.as_secs_f64() >= stretch.frame * QUICK;
                self.played = Some(Played { time: now, moment: moment.clone(), canvas, asked });
                // Not after a jump or an edit: more may follow, and all that
                // was begun would be for nothing. Nor on a quick device.
                if before.is_some() && slow {
                    self.parts().files.keep_past(AHEAD + 1);
                    let parts = self.parts.take().expect("just there");
                    let ahead = self.ahead.insert(Ahead::playing(parts, took.max(self.taking).as_secs_f64(), moment));
                    #[cfg(test)]
                    {
                        ahead.said = self.said;
                    }
                    ahead.ask_on(stretch, now, asked.1);
                }
            }
        }
        &self.played.as_ref().expect("just drawn, or before").canvas
    }

    /// Shows the one `skip` after the next of those under way.
    fn play_ahead(&mut self, stretch: &Stretch, skip: usize, asked: (f64, Instant)) {
        // The one before it isn't needed any more, and is as large.
        self.played = None;
        let taken = self.ahead.as_mut().and_then(|ahead| ahead.take(skip));
        let Some((time, ready)) = taken else {
            // A step crashed: this passes it on.
            self.parts();
            unreachable!("only a crash ends a step early");
        };
        self.trouble = ready.trouble.or(self.trouble.take());
        let mut pictures = ready.pictures.into_iter();
        let Moment { plan, overlays } = &*ready.moment;
        let canvas = composed(self.size, plan, overlays, |_, _| pictures.next().flatten());
        self.played = Some(Played { time, moment: ready.moment, canvas, asked });
        if let Some(ahead) = &mut self.ahead {
            ahead.ask_on(stretch, time, asked.1);
        }
    }

    /// Draws one moment after another, several under way at once, and gives
    /// each with why a background is still there, until `each` says false.
    pub(crate) fn render_all(
        &mut self,
        moments: impl Iterator<Item = Moment>,
        mut each: impl FnMut(Vec<u8>, Option<String>) -> bool,
    ) {
        self.parts();
        let mut ahead = Ahead::new(self.parts.take().expect("just there"));
        // One more than there are steps, as nothing here waits for a clock,
        // but not of those that are 33 MB each.
        let most = if self.size.0 * self.size.1 > LARGE { STEPS - 1 } else { STEPS + 1 };
        let mut moments = moments.map(Arc::new).enumerate();
        loop {
            while ahead.under_way() < most {
                let Some((index, moment)) = moments.next() else { break };
                ahead.ask(index as f64, moment);
            }
            if ahead.under_way() == 0 {
                break;
            }
            let Some((_, ready)) = ahead.take(0) else { break };
            let mut pictures = ready.pictures.into_iter();
            let Moment { plan, overlays } = &*ready.moment;
            let canvas = composed(self.size, plan, overlays, |_, _| pictures.next().flatten());
            if !each(canvas, ready.trouble) {
                break;
            }
        }
        self.ahead = Some(ahead);
        self.parts();
    }

    /// As on a device that takes so much longer to find people.
    #[cfg(test)]
    pub(crate) fn slowed(mut self, pause: Duration) -> Self {
        self.parts().mattes.pause = pause;
        self
    }

    /// Leaves out as many pictures as if each took so many seconds.
    #[cfg(test)]
    pub(crate) fn said_to_take(mut self, seconds: f64) -> Self {
        self.said = Some(seconds);
        self
    }

    #[cfg(test)]
    pub(crate) fn takes(&self) -> f64 {
        self.ahead.as_ref().map_or(0.0, Ahead::takes)
    }

    /// As if the last picture was asked for right now, however long this
    /// computer took: what comes next is a jump if it is far.
    #[cfg(test)]
    pub(crate) fn just_asked(&mut self) {
        if let Some(played) = &mut self.played {
            played.asked.1 = Instant::now();
        }
    }

    #[cfg(test)]
    pub(crate) fn into_files(mut self) -> Files {
        self.parts();
        self.parts.expect("just there").files
    }

    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<&Moment> {
        self.played.as_ref().map(|played| &*played.moment)
    }

    #[cfg(test)]
    pub(crate) fn shown_at(&self) -> Option<f64> {
        self.played.as_ref().map(|played| played.time)
    }

    #[cfg(test)]
    pub(crate) fn let_it_finish(&self) {
        if let Some(ahead) = &self.ahead {
            ahead.let_it_finish();
        }
    }

    #[cfg(test)]
    pub(crate) fn pulse(&self) -> Option<std::sync::Weak<std::sync::atomic::AtomicBool>> {
        self.ahead.as_ref().map(Ahead::pulse)
    }
}

/// Puts a frame together from its pictures: `plan` for the main track, then
/// each overlay on top in order. Asks for them in the order of
/// `Moment::sources`.
fn composed(
    (width, height): Size,
    plan: &FramePlan,
    overlays: &[Overlay],
    mut picture: impl FnMut(&FrameSource, u8) -> Option<Picture>,
) -> Vec<u8> {
    let mut canvas = match plan {
        FramePlan::Black => layer(width, height, None),
        FramePlan::Single(source) => {
            let picture = picture(source, 0);
            placed(width, height, Some(source), picture)
        }
        FramePlan::Blend { from, to, kind, progress } => {
            let from_frame = from.as_ref().and_then(|source| picture(source, 0));
            let to_frame = to.as_ref().and_then(|source| picture(source, 1));
            let a = placed(width, height, from.as_ref(), from_frame);
            let b = placed(width, height, to.as_ref(), to_frame);
            blend(*kind, *progress, &a, &b, width, height)
        }
    };
    for (index, overlay) in overlays.iter().enumerate() {
        if let Some(picture) = picture(&overlay.source, overlay_side(index)) {
            let target = overlay_box(picture.size, width, height, overlay);
            paste(&mut canvas, width, height, &picture.frame, target, &overlay.source.look);
        }
    }
    canvas
}

impl<Decoder> Files<Decoder> {
    fn with<Other>(self, change: impl Fn(Decoder) -> Other) -> Files<Other> {
        let all = |decoders: HashMap<DecoderKey, Decoder>| {
            decoders.into_iter().map(|(key, decoder)| (key, change(decoder))).collect()
        };
        let parked = (self.parked.0, all(self.parked.1));
        let Files { size, upscale, keeps, turns_back, patience, rough, lately, looks, .. } = self;
        Files { size, upscale, open: all(self.open), parked, keeps, turns_back, patience, rough, lately, looks }
    }
}

impl Files<IdleDecoder> {
    pub fn wake(self) -> Files {
        self.with(IdleDecoder::wake)
    }
}

impl Files {
    /// Keeps the pictures given lately from now on: playing may stop at one.
    /// With 0, no more than playing on from there takes.
    pub fn keep_past(&mut self, count: usize) {
        self.keeps = count;
        self.open.values_mut().for_each(|decoder| decoder.keep_past(count));
    }

    pub fn rest(self) -> Files<IdleDecoder> {
        self.with(VideoDecoder::rest)
    }

    fn resize(&mut self, size: Size) {
        let mut photos = HashMap::new();
        for (key, mut decoder) in std::mem::take(&mut self.open) {
            let times = if key.double { 2 } else { 1 };
            if decoder.resize(size.0 * times, size.1 * times) {
                self.open.insert(key, decoder);
            } else {
                photos.insert(key, decoder);
            }
        }
        let (parked_size, parked) = std::mem::replace(&mut self.parked, (self.size, photos));
        if parked_size == size {
            self.open.extend(parked);
        }
        self.size = size;
    }

    fn decode(&mut self, source: &FrameSource, side: u8, time: f64) -> Option<VideoFrame> {
        let kept = source.look.crop.kept();
        let key = DecoderKey {
            path: source.path.clone(),
            side,
            fill: source.fill,
            reversed: source.reversed,
            // Whichever side ends up limiting it: a tall part of a wide
            // video fills an upright frame.
            double: kept.0 * kept.1 < 0.5,
        };
        if !self.open.contains_key(&key) {
            if self.open.len() >= 8 {
                self.open.clear();
            }
            let times = if key.double { 2 } else { 1 };
            let decoder = VideoDecoder::open(&source.path, self.size.0 * times, self.size.1 * times).ok()?;
            let decoder = if source.fill {
                decoder.with_cover()
            } else if self.upscale {
                decoder.with_upscale()
            } else {
                decoder
            };
            // More pixels than the file has would only take time.
            let decoder = if key.double { decoder.without_upscale() } else { decoder };
            let mut decoder = if source.reversed {
                decoder.with_backward()
            } else if self.turns_back {
                decoder.with_turning_back()
            } else {
                decoder
            };
            decoder.keep_past(self.keeps);
            self.open.insert(key.clone(), decoder);
        }
        // Into a clip from its end: the next step goes back too.
        let back = self.turns_back && self.open.values().any(VideoDecoder::goes_back);
        let decoder = self.open.get_mut(&key)?;
        if back && !self.lately.contains(&key) {
            decoder.turn_back();
        }
        if self.turns_back && !self.lately.contains(&key) {
            self.lately.push(key);
        }
        // Finding people takes the pictures in their order.
        let Some(patience) = self.patience.filter(|_| source.look.cutout.is_none()) else {
            return decoder.frame_at(time).ok().flatten();
        };
        let (frame, exact) = decoder.frame_near(time, patience).ok()?;
        self.rough |= !exact;
        frame
    }

    /// Whether what the last picture takes is there by now.
    fn is_ready(&self) -> bool {
        self.lately.iter().filter_map(|key| self.open.get(key)).all(VideoDecoder::is_ready)
    }

    fn prepare(&mut self) -> bool {
        let share = 1.0 / self.lately.len().max(1) as f64;
        let mut more = false;
        for (key, decoder) in &mut self.open {
            if !self.lately.contains(key) {
                decoder.stop_going_back();
            } else if !more {
                more = decoder.prepare(share);
            }
        }
        more
    }

    /// Decodes a source's picture, and those that steady its cut-out, unless
    /// it `goes_on` from the one before.
    pub fn take(&mut self, source: &FrameSource, side: u8, goes_on: bool) -> Taken {
        #[cfg(test)]
        assert!(!source.path.ends_with("crash"), "asked to crash");
        let Some(cutout) = source.look.cutout else {
            return Taken { frame: self.decode(source, side, source.time), small: None, before: Vec::new() };
        };
        let (path, quality) = (&source.path, cutout.quality);
        let mut before = Vec::new();
        if !goes_on && !media::is_still(path) {
            for time in self.looks.lead_in(path, source.time, source.reversed, quality) {
                if let Some(frame) = self.decode(source, side, time) {
                    before.push(self.looks.look(path, &frame, quality, false));
                }
            }
        }
        let frame = self.decode(source, side, source.time);
        let small = frame.as_ref().map(|frame| self.looks.look(path, frame, quality, true));
        Taken { frame, small, before }
    }
}

impl Cutter {
    /// The picture without its background, if that is to go: the copy is
    /// what it was, small, where it shows blurred.
    fn cut_out(&mut self, source: &FrameSource, found: Found) -> Option<(VideoFrame, Option<VideoFrame>)> {
        let mut frame = found.frame?;
        let (Some(cutout), Some(matte)) = (source.look.cutout, found.matte) else {
            return Some((frame, None));
        };
        let whole = matches!(source.background, Background::Blur(_)).then(|| small(&frame));
        cutout::cut_out(&mut frame, matte.matte(), &cutout, &mut self.room);
        let emptied = whole.map(|whole| emptied(whole, &frame));
        Some((frame, emptied))
    }

    /// The source's picture with everything done to it but its placement.
    pub fn picture(&mut self, source: &FrameSource, side: u8, found: Found) -> Option<Picture> {
        let (mut frame, mut emptied) = self.cut_out(source, found)?;
        let look = &source.look;
        let mut size = (frame.width as f32, frame.height as f32);
        if look.crop != Crop::default() {
            cut(&mut frame, look.crop);
            if let Some(emptied) = &mut emptied {
                cut(emptied, look.crop);
            }
            // What is left fits (or fills) the canvas like a whole picture.
            let (w, h) = (frame.width as f32, frame.height as f32);
            let (across, down) = (self.size.0 as f32 / w, self.size.1 as f32 / h);
            let scale = if source.fill { across.max(down) } else { across.min(down) };
            let scale = if self.upscale || source.fill { scale } else { scale.min(1.0) };
            size = ((w * scale).round().max(1.0), (h * scale).round().max(1.0));
        }
        let width = frame.width as usize;
        apply(look, &mut frame.bgra, width);
        crate::effects::apply(&source.effects, source.clip_time, &mut frame);
        // Before the mask: the background shows around it.
        if let Some(emptied) = &mut emptied {
            let width = emptied.width as usize;
            apply(look, &mut emptied.bgra, width);
        }
        let behind = self.behind(source, &frame, emptied.as_ref(), size);
        if let Some(mask) = look.mask {
            let shape = (width, frame.height as usize);
            let kept = self.masks.get(&side).is_some_and(|(m, s, _)| *m == mask && *s == shape);
            if !kept {
                self.masks.insert(side, (mask, shape, mask.coverage(shape.0, shape.1)));
            }
            cut_out(&self.masks[&side].2, &mut frame.bgra, width);
        }
        if source.shown < 1.0 {
            let edge = (source.shown.max(0.0) * width as f32).round() as usize;
            // The left edge as seen, mirrored or not.
            let hidden = if look.flip_h { 0..width - edge } else { edge..width };
            for_rows(&mut frame.bgra, width * 4, |_, row| row[hidden.start * 4..hidden.end * 4].fill(0));
        }
        Some(Picture { frame, size, behind })
    }

    /// The canvas behind a main-track picture, if it isn't black and can be
    /// seen. Blurred, it is the picture itself, or the background taken out
    /// of it.
    fn behind(
        &self,
        source: &FrameSource,
        frame: &VideoFrame,
        emptied: Option<&VideoFrame>,
        size: (f32, f32),
    ) -> Option<Vec<u8>> {
        if source.background == Background::Black {
            return None;
        }
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let covered = size.0 >= width as f32
            && size.1 >= height as f32
            && source.look.in_place()
            && source.look.mask.is_none()
            && source.shown >= 1.0
            && frame.bgra.chunks_exact(4).all(|pixel| pixel[3] == 255);
        if covered {
            return None;
        }
        match source.background {
            Background::Black => None,
            Background::Color(color) => {
                let [b, g, r, _] = color.to_le_bytes();
                Some([b, g, r, 255].repeat(width * height))
            }
            Background::Blur(much) => Some(blurred(emptied.unwrap_or(frame), width, height, much)),
        }
    }
}

/// The background with `picture` on it, placed the way its look says.
fn placed(width: u32, height: u32, source: Option<&FrameSource>, picture: Option<Picture>) -> Vec<u8> {
    let (Some(source), Some(Picture { frame, size, behind })) = (source, picture) else {
        return layer(width, height, None);
    };
    // Nothing is under the main track to blend with.
    let look = Look { blend: BlendMode::Normal, ..source.look };
    let own_size = size == (frame.width as f32, frame.height as f32);
    // The common case: nothing to turn, resize or blend.
    if behind.is_none() && own_size && look.in_place() && look.key.is_none() && !media::is_still(&source.path) {
        return layer(width, height, Some(&frame));
    }
    let mut canvas = behind.unwrap_or_else(|| layer(width, height, None));
    let target = Target {
        center: (
            width as f32 * (0.5 + look.offset.0),
            height as f32 * (0.5 + look.offset.1),
        ),
        size: (size.0 * look.zoom, size.1 * look.zoom),
    };
    paste(&mut canvas, width, height, &frame, target, &look);
    canvas
}

/// Cuts the sides off a picture.
fn cut(frame: &mut VideoFrame, crop: Crop) {
    let part = |size: u32, before: f32, after: f32| {
        let from = ((before * size as f32).round() as usize).min(size as usize - 1);
        let to = size as usize - (after * size as f32).round() as usize;
        from..to.clamp(from + 1, size as usize)
    };
    let columns = part(frame.width, crop.left, crop.right);
    let lines = part(frame.height, crop.top, crop.bottom);
    let row = frame.width as usize * 4;
    let mut bgra = Vec::with_capacity(columns.len() * lines.len() * 4);
    for line in lines.clone() {
        bgra.extend_from_slice(&frame.bgra[line * row + columns.start * 4..line * row + columns.end * 4]);
    }
    (frame.width, frame.height, frame.bgra) = (columns.len() as u32, lines.len() as u32, bgra);
}

/// The longer side of pictures to be blurred: nothing finer than that
/// survives, so the work is the same at every canvas size.
const BLURRED: f32 = 120.0;

/// A small copy of a picture, enough to blur.
fn small(frame: &VideoFrame) -> VideoFrame {
    let (w, h) = (frame.width as f32, frame.height as f32);
    let scale = (BLURRED / w.max(h)).min(1.0);
    let side = |size: f32| ((size * scale).round() as usize).max(1);
    let from = Pixels { bgra: &frame.bgra, width: frame.width as usize, height: frame.height as usize };
    let bgra = shrink(from, side(w), side(h));
    VideoFrame { width: side(w) as u32, height: side(h) as u32, bgra, time: frame.time }
}

/// A `small` picture without the people that are in `cut`: what is around
/// them spreads over their place.
fn emptied(whole: VideoFrame, cut: &VideoFrame) -> VideoFrame {
    let (width, height) = (whole.width as usize, whole.height as usize);
    let mut left = whole.bgra.clone();
    for (pixel, person) in left.chunks_exact_mut(4).zip(small(cut).bgra.chunks_exact(4)) {
        // Not even an edge of them, which would tint what spreads.
        let share = 255 - (person[3] as u32 * 3).min(255);
        pixel.iter_mut().for_each(|value| *value = (*value as u32 * share / 255) as u8);
    }
    let mut filled = left.clone();
    // From near first, then from ever farther away.
    for radius in [3.0, 8.0, 20.0, 60.0] {
        let mut spread = left.clone();
        blur(&mut spread, width, height, radius);
        for (pixel, near) in filled.chunks_exact_mut(4).zip(spread.chunks_exact(4)) {
            let missing = 255 - pixel[3] as u32;
            // Too little to tell a color from is no color.
            if missing > 0 && near[3] > 8 {
                for c in 0..4 {
                    pixel[c] = (pixel[c] as u32 + near[c] as u32 * missing / near[3] as u32).min(255) as u8;
                }
            }
        }
    }
    // People everywhere: then they are the background.
    for (pixel, whole) in filled.chunks_exact_mut(4).zip(whole.bgra.chunks_exact(4)) {
        if pixel[3] == 0 {
            pixel.copy_from_slice(whole);
        }
    }
    VideoFrame { bgra: filled, ..whole }
}

/// A blurred copy of a picture covering the whole canvas.
fn blurred(frame: &VideoFrame, width: usize, height: usize, much: f32) -> Vec<u8> {
    let small = small(frame);
    let (sw, sh, mut bgra) = (small.width as usize, small.height as usize, small.bgra);
    for pixel in bgra.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    blur(&mut bgra, sw, sh, 1.5 + much.clamp(0.0, 1.0) * 8.0);
    // Small pixels per canvas pixel when the canvas is just covered.
    let step = (sw as f32 / width as f32).min(sh as f32 / height as f32);
    let start = |size: usize, canvas: usize| (size as f32 - canvas as f32 * step) / 2.0;
    let mut canvas = vec![0; width * height * 4];
    let origin = (start(sw, width), start(sh, height));
    resample(Pixels { bgra: &bgra, width: sw, height: sh }, &mut canvas, width, origin, (step, step));
    canvas
}

/// Black with `frame` centered on it; a frame bigger than the canvas
/// (filling it) is cropped around its center.
pub fn layer(width: u32, height: u32, frame: Option<&VideoFrame>) -> Vec<u8> {
    let mut canvas = [0u8, 0, 0, 255].repeat(width as usize * height as usize);
    let Some(frame) = frame else {
        return canvas;
    };
    let w = frame.width.min(width) as usize;
    let h = frame.height.min(height) as usize;
    let left = (width as usize - w) / 2;
    let top = (height as usize - h) / 2;
    let crop_x = (frame.width as usize - w) / 2;
    let crop_y = (frame.height as usize - h) / 2;
    let source_row = frame.width as usize * 4;
    for y in 0..h {
        let row = (crop_y + y) * source_row + crop_x * 4;
        let src = &frame.bgra[row..row + w * 4];
        let start = ((top + y) * width as usize + left) * 4;
        let out = &mut canvas[start..start + w * 4];
        out.copy_from_slice(src);
        // Premultiplied colors over black are the colors themselves.
        for pixel in out.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    canvas
}

/// Where a picture goes on the canvas, in canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub center: (f32, f32),
    /// Before turning.
    pub size: (f32, f32),
}

/// Where an overlay goes: its scale and position (0..1 of the canvas),
/// kept inside the frame, then moved and zoomed as its look says.
fn overlay_box(size: (f32, f32), width: u32, height: u32, overlay: &Overlay) -> Target {
    let look = &overlay.source.look;
    let along = |size: f32, canvas: u32, position: f32, offset: f32| {
        let size = (size * overlay.scale).round().clamp(1.0, canvas as f32);
        let start = (position * canvas as f32 - size / 2.0).round().clamp(0.0, canvas as f32 - size);
        (start + size / 2.0 + offset * canvas as f32, size * look.zoom)
    };
    let (cx, w) = along(size.0, width, overlay.position.0, look.offset.0);
    let (cy, h) = along(size.1, height, overlay.position.1, look.offset.1);
    Target { center: (cx, cy), size: (w, h) }
}

/// Draws `frame` over the canvas at `target`, turned, mirrored and blended
/// as `look` says. Bilinear sampling; alpha is premultiplied.
pub fn paste(canvas: &mut [u8], width: u32, height: u32, frame: &VideoFrame, target: Target, look: &Look) {
    let (tw, th) = target.size;
    let opacity = look.opacity.clamp(0.0, 1.0);
    if tw < 1.0 || th < 1.0 || opacity <= 0.0 {
        return;
    }
    let (sin, cos) = look.rotation.to_radians().sin_cos();
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let (cx, cy) = target.center;
    // Source pixels per canvas pixel; negative mirrors.
    let step_x = sw as f32 / tw * if look.flip_h { -1.0 } else { 1.0 };
    let step_y = sh as f32 / th * if look.flip_v { -1.0 } else { 1.0 };
    // The canvas area the turned picture can touch.
    let reach = |a: f32, b: f32| (a.abs() + b.abs()) / 2.0 + 1.0;
    let (rx, ry) = (reach(tw * cos, th * sin), reach(tw * sin, th * cos));
    let span = |center: f32, reach: f32, size: u32| {
        let from = (center - reach).floor().clamp(0.0, size as f32) as usize;
        let to = (center + reach).ceil().clamp(0.0, size as f32) as usize;
        from..to
    };
    let (columns, lines) = (span(cx, rx, width), span(cy, ry, height));
    let alpha = (opacity * 256.0).round() as u32;
    let row = width as usize * 4;
    let at = |x: usize, y: usize| pixel(&frame.bgra, y * sw + x);
    let blend = look.blend;
    // Upright at its own size, on whole pixels: no sampling needed.
    let start = (cx - sw as f32 / 2.0, cy - sh as f32 / 2.0);
    let exact = look.rotation == 0.0
        && (step_x.abs() - 1.0).abs() < 1e-6
        && (step_y.abs() - 1.0).abs() < 1e-6
        && start.0.fract() == 0.0
        && start.1.fract() == 0.0;
    let canvas = &mut canvas[lines.start * row..lines.end * row];
    // Copying alone is done before many threads have started.
    let threads = match canvas.len() {
        ..0x4_0000 => 1,
        length if exact => length.div_ceil(960 * 540 * 4).min(4),
        _ => 8,
    };
    spread(canvas, row, threads, |line, out| {
        let y = lines.start + line;
        if exact {
            let from = y as i64 - start.1 as i64;
            if from < 0 || from >= sh as i64 {
                return;
            }
            let from = if look.flip_v { sh - 1 - from as usize } else { from as usize };
            // What of the picture's line is on the canvas.
            let hidden = (-start.0).max(0.0) as usize;
            let out = &mut out[(start.0.max(0.0) as usize).min(width as usize) * 4..];
            let line = &frame.bgra[from * sw * 4..(from + 1) * sw * 4];
            if look.flip_h {
                for (out, over) in out.chunks_exact_mut(4).zip(line.chunks_exact(4).rev().skip(hidden)) {
                    lay_over(out, pixel(over, 0), alpha, blend);
                }
                return;
            }
            // Most of a picture is solid or empty: several pixels at once.
            for (out, over) in out.chunks_mut(32).zip(line[(hidden * 4).min(line.len())..].chunks(32)) {
                let solid = over.chunks_exact(4).fold(255, |all, over| all & over[3]) == 255;
                if solid && alpha == 256 && blend == BlendMode::Normal && out.len() == over.len() {
                    out.copy_from_slice(over);
                } else if over.chunks_exact(4).fold(0, |any, over| any | over[3]) > 0 {
                    for (out, over) in out.chunks_exact_mut(4).zip(over.chunks_exact(4)) {
                        lay_over(out, pixel(over, 0), alpha, blend);
                    }
                }
            }
            return;
        }
        let out = out[columns.start * 4..columns.end * 4].chunks_exact_mut(4);
        let dy = y as f32 + 0.5 - cy;
        for (x, out) in columns.clone().zip(out) {
            let dx = x as f32 + 0.5 - cx;
            // Back from the canvas to the picture.
            let u = (dx * cos + dy * sin) * step_x + sw as f32 / 2.0;
            let v = (dy * cos - dx * sin) * step_y + sh as f32 / 2.0;
            if u < 0.0 || v < 0.0 || u >= sw as f32 || v >= sh as f32 {
                continue;
            }
            // In 256ths of a pixel, measured between pixel centers.
            let fx = ((u - 0.5).max(0.0) * 256.0 + 0.5) as usize;
            let fy = ((v - 0.5).max(0.0) * 256.0 + 0.5) as usize;
            let (x0, y0) = ((fx >> 8).min(sw - 1), (fy >> 8).min(sh - 1));
            let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
            let (wx, wy) = ((fx & 255) as u32, (fy & 255) as u32);
            let top = lerp(at(x0, y0), at(x1, y0), wx);
            let bottom = lerp(at(x0, y1), at(x1, y1), wx);
            lay_over(out, lerp(top, bottom, wy), alpha, blend);
        }
    });
}

/// One premultiplied BGRA pixel over an opaque one, at `alpha` 256ths.
#[inline(always)]
fn lay_over(under: &mut [u8], pixel: u32, alpha: u32, blend: BlendMode) {
    let pixel = if alpha == 256 { pixel } else { lerp(0, pixel, alpha) };
    let covered = pixel >> 24;
    if covered == 0 {
        return;
    }
    let over = pixel.to_le_bytes();
    if blend != BlendMode::Normal {
        return mix_in(under, over, blend);
    }
    if covered == 255 {
        under[..4].copy_from_slice(&over);
        return;
    }
    let left = 255 - covered;
    for (under, over) in under.iter_mut().zip(over).take(3) {
        *under = (over as u32 + (*under as u32 * left + 127) / 255).min(255) as u8;
    }
    under[3] = 255;
}

/// One premultiplied BGRA pixel blended into an opaque one.
#[inline]
fn mix_in(under: &mut [u8], over: [u8; 4], blend: BlendMode) {
    let share = |a: u32, b: u32| (a * b + 127) / 255;
    let alpha = over[3] as u32;
    for (under, over) in under.iter_mut().zip(over).take(3) {
        let (below, over) = (*under as u32, over as u32);
        // What is under, where the picture covers it: `over` is already
        // that much of its color.
        let part = share(below, alpha);
        let rest = below - part;
        let mixed = match blend {
            BlendMode::Normal => rest + over,
            BlendMode::Multiply => rest + share(over, below),
            BlendMode::Screen => below + over - share(over, below),
            BlendMode::Overlay if below < 128 => rest + 2 * share(over, below),
            BlendMode::Overlay => rest + alpha - 2 * share(alpha.saturating_sub(over), 255 - below),
            BlendMode::Darken => rest + over.min(part),
            BlendMode::Lighten => rest + over.max(part),
            BlendMode::Add => below + over,
            BlendMode::Difference => rest + over.abs_diff(part),
        };
        *under = mixed.min(255) as u8;
    }
}

/// `a` giving way to `b` at `progress` (0 → 1).
pub fn blend(
    kind: TransitionKind,
    progress: f32,
    a: &[u8],
    b: &[u8],
    width: u32,
    height: u32,
) -> Vec<u8> {
    let p = progress.clamp(0.0, 1.0);
    let (w, h) = (width as usize, height as usize);
    match kind {
        TransitionKind::Dissolve => mix(a, b, p),
        TransitionKind::FadeBlack | TransitionKind::FadeWhite => {
            let value = if kind == TransitionKind::FadeWhite { 255 } else { 0 };
            let plain = [value, value, value, 255].repeat(w * h);
            if p < 0.5 {
                mix(a, &plain, p * 2.0)
            } else {
                mix(&plain, b, p * 2.0 - 1.0)
            }
        }
        TransitionKind::WipeLeft => {
            // `b` is revealed from the left edge.
            let edge = (p * w as f32).round() as usize;
            let mut out = a.to_vec();
            for y in 0..h {
                let row = y * w * 4;
                out[row..row + edge * 4].copy_from_slice(&b[row..row + edge * 4]);
            }
            out
        }
        TransitionKind::WipeRight => {
            // `b` is revealed from the right edge.
            let edge = w - (p * w as f32).round() as usize;
            let mut out = a.to_vec();
            for y in 0..h {
                let row = y * w * 4;
                out[row + edge * 4..row + w * 4].copy_from_slice(&b[row + edge * 4..row + w * 4]);
            }
            out
        }
        // Sliding right is sliding left backwards, with the sides swapped.
        TransitionKind::SlideRight => {
            blend(TransitionKind::SlideLeft, 1.0 - p, b, a, width, height)
        }
        TransitionKind::SlideUp => {
            let shift = (p * h as f32).round() as usize * w * 4;
            [&a[shift..], &b[..shift]].concat()
        }
        TransitionKind::SlideDown => blend(TransitionKind::SlideUp, 1.0 - p, b, a, width, height),
        TransitionKind::Zoom => {
            // `a` rushes past the viewer while `b` shows through.
            let picture = VideoFrame { width, height, bgra: a.to_vec(), time: 0.0 };
            let grown = 1.0 + p * p * 1.5;
            let target = Target {
                center: (width as f32 / 2.0, height as f32 / 2.0),
                size: (width as f32 * grown, height as f32 * grown),
            };
            let mut out = b.to_vec();
            let look = Look { opacity: 1.0 - p, ..Look::default() };
            paste(&mut out, width, height, &picture, target, &look);
            out
        }
        TransitionKind::Circle => {
            // `b` opens from the center.
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            let radius = p * (cx * cx + cy * cy).sqrt();
            let mut out = a.to_vec();
            for y in 0..h {
                let dy = y as f32 + 0.5 - cy;
                let half = (radius * radius - dy * dy).max(0.0).sqrt();
                let from = (cx - half).round().max(0.0) as usize;
                let to = ((cx + half).round() as usize).min(w);
                let row = y * w * 4;
                out[row + from * 4..row + to * 4].copy_from_slice(&b[row + from * 4..row + to * 4]);
            }
            out
        }
        TransitionKind::SlideLeft => {
            // `a` slides out to the left as `b` pushes in from the right.
            let shift = (p * w as f32).round() as usize;
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                let row = y * w * 4;
                let keep = w - shift;
                out[row..row + keep * 4].copy_from_slice(&a[row + shift * 4..row + w * 4]);
                out[row + keep * 4..row + w * 4].copy_from_slice(&b[row..row + shift * 4]);
            }
            out
        }
    }
}

fn mix(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let t = (t.clamp(0.0, 1.0) * 256.0) as u32;
    a.iter()
        .zip(b)
        .map(|(&a, &b)| ((a as u32 * (256 - t) + b as u32 * t) >> 8) as u8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: PathBuf, look: Look) -> FrameSource {
        FrameSource {
            path,
            time: 0.0,
            fill: false,
            look,
            reversed: false,
            effects: Vec::new(),
            clip_time: 0.0,
            shown: 1.0,
            background: Background::Black,
        }
    }

    fn solid(value: u8, w: usize, h: usize) -> Vec<u8> {
        [value, value, value, 255].repeat(w * h)
    }

    #[test]
    fn blends_match_their_names() {
        let (w, h) = (10, 2);
        let a = solid(0, w, h);
        let b = solid(200, w, h);
        let at = |out: &[u8], x: usize| out[x * 4];

        let half = blend(TransitionKind::Dissolve, 0.5, &a, &b, w as u32, h as u32);
        assert_eq!(at(&half, 5), 100);

        let fade = blend(TransitionKind::FadeBlack, 0.5, &b, &b, w as u32, h as u32);
        assert_eq!(at(&fade, 5), 0, "black in the middle");

        let wipe = blend(TransitionKind::WipeLeft, 0.3, &a, &b, w as u32, h as u32);
        assert_eq!((at(&wipe, 2), at(&wipe, 3)), (200, 0));

        let mut ramp = vec![0u8; w * h * 4];
        for x in 0..w {
            ramp[x * 4] = x as u8;
        }
        let slide = blend(TransitionKind::SlideLeft, 0.2, &ramp, &b, w as u32, 1);
        assert_eq!((at(&slide, 0), at(&slide, 7), at(&slide, 8)), (2, 9, 200));
    }

    #[test]
    fn layer_centers_the_frame() {
        let frame = VideoFrame {
            width: 2,
            height: 2,
            bgra: [9u8, 9, 9, 255].repeat(4),
            time: 0.0,
        };
        let out = layer(4, 2, Some(&frame));
        let px = |x: usize| out[x * 4];
        assert_eq!((px(0), px(1), px(2), px(3)), (0, 9, 9, 0));
    }

    #[test]
    fn a_see_through_frame_sits_on_black() {
        let frame = VideoFrame { width: 2, height: 2, bgra: [127u8; 16].to_vec(), time: 0.0 };
        assert_eq!(layer(2, 2, Some(&frame)), [127u8, 127, 127, 255].repeat(4));
    }

    #[test]
    fn overlays_paste_scaled_and_placed() {
        let frame = VideoFrame {
            width: 4,
            height: 4,
            bgra: [200u8, 200, 200, 255].repeat(16),
            time: 0.0,
        };
        let mut canvas = [0u8, 0, 0, 255].repeat(8 * 8);
        // Half size in the top-right corner (pushed inside the frame).
        let overlay = Overlay {
            source: source("a.mp4".into(), Look::default()),
            scale: 0.5,
            position: (1.0, 0.0),
        };
        let target = overlay_box((4.0, 4.0), 8, 8, &overlay);
        paste(&mut canvas, 8, 8, &frame, target, &overlay.source.look);
        let px = |x: usize, y: usize| canvas[(y * 8 + x) * 4];
        assert_eq!((px(6, 0), px(7, 1)), (200, 200));
        assert_eq!((px(5, 0), px(6, 2)), (0, 0));
    }

    #[test]
    fn a_filling_frame_is_cropped_around_its_center() {
        // 6 wide, 2 high: columns 0..6 hold their own index.
        let mut bgra = Vec::new();
        for _ in 0..2 {
            for x in 0..6u8 {
                bgra.extend_from_slice(&[x, x, x, 255]);
            }
        }
        let frame = VideoFrame { width: 6, height: 2, bgra, time: 0.0 };
        let out = layer(2, 2, Some(&frame));
        assert_eq!((out[0], out[4]), (2, 3), "the middle two columns");
    }

    /// A 4x2 picture, columns 10, 20, 30, 40, on an 8x8 canvas.
    fn pasted(look: Look, center: (f32, f32)) -> impl Fn(usize, usize) -> u8 {
        let row: Vec<u8> = [10u8, 20, 30, 40].iter().flat_map(|&v| [v, v, v, 255]).collect();
        let frame = VideoFrame { width: 4, height: 2, bgra: row.repeat(2), time: 0.0 };
        let mut canvas = [0u8, 0, 0, 255].repeat(64);
        paste(&mut canvas, 8, 8, &frame, Target { center, size: (4.0, 2.0) }, &look);
        move |x, y| canvas[(y * 8 + x) * 4]
    }

    #[test]
    fn pictures_turn_mirror_and_fade() {
        let center = (4.0, 4.0);
        let plain = pasted(Look::default(), center);
        assert_eq!([2, 3, 4, 5].map(|x| plain(x, 3)), [10, 20, 30, 40]);
        assert_eq!((plain(1, 3), plain(2, 2)), (0, 0));

        let mirrored = pasted(Look { flip_h: true, ..Look::default() }, center);
        assert_eq!([2, 3, 4, 5].map(|x| mirrored(x, 3)), [40, 30, 20, 10]);

        // Clockwise: what was on the left is on top.
        let turned = pasted(Look { rotation: 90.0, ..Look::default() }, center);
        assert_eq!([2, 3, 4, 5].map(|y| turned(3, y)), [10, 20, 30, 40]);
        assert_eq!(turned(2, 3), 0);

        let faded = pasted(Look { opacity: 0.5, ..Look::default() }, center);
        assert_eq!(faded(5, 3), 20);

        // Partly or wholly outside is fine.
        assert_eq!(pasted(Look::default(), (0.0, 0.0))(1, 0), 40);
        assert_eq!(pasted(Look::default(), (-50.0, 90.0))(0, 0), 0);
    }

    #[test]
    fn every_transition_starts_at_a_and_ends_at_b() {
        let (w, h) = (12, 8);
        let (a, b) = (solid(40, w, h), solid(200, w, h));
        for kind in TransitionKind::ALL {
            let at = |p| blend(kind, p, &a, &b, w as u32, h as u32);
            assert_eq!(at(0.0), a, "{kind:?} starts");
            assert_eq!(at(1.0), b, "{kind:?} ends");
            assert_eq!(at(0.4).len(), a.len(), "{kind:?}");
        }
    }

    /// One pixel of `over` (premultiplied) on a gray of `under`.
    fn mixed(blend: BlendMode, under: u8, over: [u8; 4]) -> u8 {
        let mut canvas = [under, under, under, 255];
        lay_over(&mut canvas, u32::from_le_bytes(over), 256, blend);
        assert_eq!(canvas[3], 255);
        canvas[0]
    }

    #[test]
    fn blend_modes_do_what_their_names_say() {
        let at = |blend| [mixed(blend, 200, [100, 100, 100, 255]), mixed(blend, 50, [100, 100, 100, 255])];
        assert_eq!(at(BlendMode::Normal), [100, 100]);
        assert_eq!(at(BlendMode::Multiply), [78, 20]);
        assert_eq!(at(BlendMode::Screen), [222, 130]);
        assert_eq!(at(BlendMode::Overlay), [189, 40]);
        assert_eq!(at(BlendMode::Darken), [100, 50]);
        assert_eq!(at(BlendMode::Lighten), [200, 100]);
        assert_eq!(at(BlendMode::Add), [255, 150]);
        assert_eq!(at(BlendMode::Difference), [100, 50]);
        for blend in BlendMode::ALL {
            assert_eq!(mixed(blend, 90, [0; 4]), 90, "{blend:?}: see-through changes nothing");
            // Half there is halfway, give or take rounding.
            let (full, half) = (mixed(blend, 90, [160, 160, 160, 255]), mixed(blend, 90, [80, 80, 80, 128]));
            assert!((half as i32 - (90 + full as i32) / 2).abs() <= 2, "{blend:?}: {full} {half}");
        }
    }

    /// A photo, left half red and right half blue, rendered 160x90.
    fn shot(name: &str, size: (u32, u32), change: impl FnOnce(&mut FrameSource)) -> impl Fn(usize, usize) -> [u8; 3] {
        let path = std::env::temp_dir().join(format!("gume-render-{}-{name}.png", std::process::id()));
        image::RgbImage::from_fn(size.0, size.1, |x, _| image::Rgb(if x < size.0 / 2 { [255, 0, 0] } else { [0, 0, 255] }))
            .save(&path)
            .unwrap();
        let mut source = source(path.clone(), Look::default());
        change(&mut source);
        let canvas = Decoders::new((160, 90), true).render(&FramePlan::Single(source));
        let _ = std::fs::remove_file(path);
        move |x, y| {
            let at = (y * 160 + x) * 4;
            assert_eq!(canvas[at + 3], 255);
            [canvas[at + 2], canvas[at + 1], canvas[at]]
        }
    }

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0, 0, 0];

    #[test]
    fn a_cropped_picture_fits_the_frame_anew() {
        // The left quarter of a wide picture is as tall as the frame allows.
        let at = shot("crop", (320, 180), |source| source.look.crop = Crop { right: 0.75, ..Crop::default() });
        assert_eq!([at(65, 5), at(80, 45), at(95, 85)], [RED; 3]);
        assert_eq!([at(50, 45), at(110, 45)], [BLACK; 2]);
        // The middle of it, half of each side: the frame is full again.
        let middle = Crop { left: 0.25, right: 0.25, top: 0.25, bottom: 0.25 };
        let at = shot("middle", (320, 180), |source| source.look.crop = middle);
        assert_eq!([at(2, 2), at(70, 88), at(90, 2), at(157, 88)], [RED, RED, BLUE, BLUE]);
        // Filling covers it, also from a file smaller than the frame.
        for size in [(640, 360), (64, 36)] {
            let at = shot("filled", size, |source| {
                source.look.crop = Crop { left: 0.35, right: 0.35, ..Crop::default() };
                source.fill = true;
            });
            assert_eq!([at(2, 2), at(70, 88), at(90, 2), at(157, 88)], [RED, RED, BLUE, BLUE], "{size:?}");
        }
    }

    #[test]
    fn the_background_shows_where_the_picture_does_not() {
        let at = shot("color", (90, 90), |source| source.background = Background::Color(0x10_80_F0));
        assert_eq!([at(5, 45), at(60, 45), at(100, 45)], [[0x10, 0x80, 0xF0], RED, BLUE]);
        let at = shot("blur", (90, 90), |source| source.background = Background::Blur(0.5));
        let (left, right) = (at(5, 45), at(154, 45));
        assert!(left[0] > 200 && left[2] < 40 && right[2] > 200, "{left:?} {right:?}");
        // Around a mask too.
        let at = shot("around", (160, 90), |source| {
            source.background = Background::Color(0xFFFFFF);
            source.look.mask = Some(Mask::default());
        });
        assert_eq!([at(2, 2), at(75, 45)], [[255; 3], RED]);
    }

    #[test]
    fn masks_wipes_and_effects_reach_the_frame() {
        let at = shot("mask", (160, 90), |source| {
            source.look.mask = Some(Mask { invert: true, ..Mask::default() });
        });
        assert_eq!([at(2, 2), at(75, 45), at(157, 45)], [RED, BLACK, BLUE]);
        let at = shot("wipe", (160, 90), |source| source.shown = 0.25);
        assert_eq!([at(38, 45), at(42, 45)], [RED, BLACK]);
        let at = shot("mirrored-wipe", (160, 90), |source| {
            source.shown = 0.25;
            source.look.flip_h = true;
        });
        assert_eq!([at(38, 45), at(42, 45)], [BLUE, BLACK]);
        let at = shot("effect", (160, 90), |source| {
            source.effects = vec![crate::effects::Effect { kind: crate::effects::EffectKind::Blur, intensity: 1.0 }];
        });
        assert!(at(80, 45)[0] > 90 && at(80, 45)[2] > 90 && at(5, 45) == RED);
    }

    /// Red, green, blue, played backwards at twice the speed, with a mask on
    /// an overlay of the same file.
    #[test]
    fn a_reversed_clip_renders_from_its_end() {
        use crate::video_track::{LaneKind, VideoTrack};
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/rgb-3s.mp4");
        let info = media::probe(&path).unwrap();
        let mut track = VideoTrack::default();
        let media = track.add_media(path, info);
        let clip = track.append(media).unwrap();
        track.set_speed(clip, 2.0);
        track.set_reversed(clip, true);
        let over = track.add_to_lane(LaneKind::Video, media, 0.0).unwrap();
        track.set_look(over, Look { mask: Some(Mask::default()), blend: BlendMode::Lighten, ..Look::default() });
        let mut decoders = Decoders::new((160, 90), true);
        for step in 0..45 {
            let time = step as f64 / 30.0;
            let canvas = decoders.render_with(&track.frame_plan(time), &track.overlays(time));
            let main = [&canvas[2..3], &canvas[1..2], &canvas[0..1]].map(|c| c[0]);
            let expected = 2 - (time / 0.5 + 0.01) as usize;
            if (time % 0.5 - 0.25).abs() < 0.2 {
                assert!((0..3).all(|c| (main[c] > 130) == (c == expected)), "{time}: {main:?}");
            }
            if time < 0.4 {
                let middle = (45 * 160 + 80) * 4;
                assert!(canvas[middle + 2] > 150 && canvas[middle] > 150, "red over blue at {time}");
            }
        }
    }

    /// How long a 1080p frame takes: `cargo test --release -p gume-editor
    /// frame_times -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn frame_times() {
        let bgra: Vec<u8> = (0..1920 * 1080u32).flat_map(|n| (n.wrapping_mul(2_654_435_761) | 0xFF00_0000).to_le_bytes()).collect();
        let frame = VideoFrame { width: 1920, height: 1080, bgra, time: 0.0 };
        let time = |name: &str, work: &mut dyn FnMut(&mut VideoFrame)| {
            // The best of a few: other programs only ever add to it.
            let mut spent = std::time::Duration::MAX;
            for _ in 0..10 {
                let mut frame = frame.clone();
                let start = std::time::Instant::now();
                work(&mut frame);
                spent = spent.min(start.elapsed());
            }
            println!("{name}: {:.1} ms", spent.as_secs_f64() * 1000.0);
        };
        for kind in crate::effects::EffectKind::ALL {
            let effect = [crate::effects::Effect { kind, intensity: 1.0 }];
            time(kind.label(), &mut |frame| crate::effects::apply(&effect, 0.1, frame));
        }
        let look = Look {
            filter: Some(crate::look::Filter { kind: crate::look::FilterKind::Sepia, strength: 0.5 }),
            ..Look::default()
        };
        time("Filter", &mut |frame| apply(&look, &mut frame.bgra, 1920));
        let look = Look { color: crate::look::ColorAdjust { hue: 0.4, vignette: 0.5, ..Default::default() }, ..look };
        time("Filter and hue", &mut |frame| apply(&look, &mut frame.bgra, 1920));
        time("Background", &mut |frame| drop(blurred(frame, 1920, 1080, 1.0)));
        for shape in crate::mask::MaskShape::ALL {
            time(shape.label(), &mut |_| drop(Mask::new(shape).coverage(1920, 1080)));
        }
        for blend in [BlendMode::Normal, BlendMode::Overlay] {
            let look = Look { rotation: 10.0, opacity: 0.8, blend, ..Look::default() };
            let mut canvas = [90u8, 90, 90, 255].repeat(1920 * 1080);
            let target = Target { center: (960.0, 540.0), size: (1920.0, 1080.0) };
            time(blend.label(), &mut |frame| paste(&mut canvas, 1920, 1080, frame, target, &look));
        }
    }

    /// Dragged back through two clips with another on top: what shows in the
    /// end is what an export would, and only the preview is ever rough.
    #[test]
    fn a_preview_settles_on_the_very_picture() {
        use crate::video_track::{LaneKind, VideoTrack};
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/rgb-3s.mp4");
        let info = media::probe(&path).unwrap();
        let mut track = VideoTrack::default();
        let media = track.add_media(path, info);
        track.append(media).unwrap();
        track.append(media).unwrap();
        track.add_to_lane(LaneKind::Video, media, 1.0).unwrap();
        let (mut moved, mut plain) = (Decoders::new((160, 90), true).for_moving(), Decoders::new((160, 90), true));
        let mut redrawn = 0;
        for step in (0..170).rev().chain(20..60) {
            let time = (step as f64 + 0.5) / 30.0;
            let (plan, overlays) = (track.frame_plan(time), track.overlays(time));
            let mut canvas = moved.render_soon(&plan, &overlays);
            // Now and then the hand doesn't wait.
            for _ in 0..if step % 4 == 0 { usize::MAX } else { 3 } {
                match moved.settle() {
                    Settle::Redraw => {
                        canvas = moved.render_soon(&plan, &overlays);
                        redrawn += 1;
                    }
                    Settle::More => {}
                    Settle::Done => break,
                }
            }
            if moved.is_exact() {
                let expected = plain.render_with(&plan, &overlays);
                let off = canvas.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(off <= 4, "step {step}: {off}");
            } else {
                assert!(step % 4 != 0, "step {step} never settled");
            }
        }
        assert!(redrawn > 0, "nothing was rough");
        assert!(plain.settle() == Settle::Done);
    }
}
