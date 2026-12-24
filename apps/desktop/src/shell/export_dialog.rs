//! The export window: what kind of file, how much of the timeline, and only
//! the settings that kind has, with the size to expect.

use std::rc::Rc;

use gpui::{AnyElement, App, Context, SharedString, Window, div, prelude::*, px};

use super::Shell;
use crate::assets::Icon;
use crate::components::{Button, ButtonSize, Select, SelectOption, dialog, icon_tabs, icon_view, segmented};
use crate::export::{
    AUDIO_BIT_RATES, ExportFormat, ExportQuality, FRAME_RATES, GIF_FRAME_RATES, GifSize, Resolution, VIDEO_BIT_RATES,
    OutputOptions, encode_settings, estimated_output_size, needs_fine_model, uses_fine_model,
};
use crate::panels::{fine_model, format_duration};
use crate::project::Project;
use crate::theme::ActiveTheme;

/// The formats behind each tab.
const KINDS: [(Icon, &str, &[ExportFormat]); 4] = [
    (Icon::Film, "Video", &[ExportFormat::Mp4, ExportFormat::Hevc]),
    (Icon::Music, "Audio", &[ExportFormat::M4a, ExportFormat::Wav]),
    (Icon::Repeat, "GIF", &[ExportFormat::Gif]),
    (Icon::Image, "Picture", &[ExportFormat::Png]),
];

/// How tall the box is that offers the fine background removal model.
const FINE_HEIGHT: f32 = 100.;

/// Credit the H.264 codec's licence asks for, where it is Cisco's.
fn codec_notice() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    return Some(editor::openh264::NOTICE);
    #[cfg(not(target_os = "linux"))]
    None
}

fn file_size(bytes: f64) -> String {
    match bytes {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.0} MB", b / 1e6),
        b => format!("{:.0} KB", (b / 1e3).max(1.0)),
    }
}

fn megabits(rate: u32) -> String {
    format!("{} Mb/s", rate / 1_000_000)
}

type Set = Rc<dyn Fn(&mut Project, usize)>;

impl Shell {
    pub(super) fn export_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *window.theme();
        let colors = theme.colors;
        let project = self.project.read(cx);
        let (options, output) = (project.export_options, project.output_now());
        let format = output.format;
        let settings = encode_settings(&project.video, options);
        let duration = project.duration();
        let bytes = estimated_output_size(&project.video, options, &output, duration);
        let source_fps = project.video.frame_rate().round() as u32;
        let marks = project.marked_range();
        let needs_fine = needs_fine_model(&project.video, &output);
        // One picture takes no time either way.
        let slow = format != ExportFormat::Png && uses_fine_model(&project.video, &output);
        let video_needs_fine =
            needs_fine_model(&project.video, &OutputOptions { format: ExportFormat::Mp4, ..output });
        let fine = needs_fine.then(|| {
            div()
                .flex()
                .flex_col()
                .justify_between()
                .h(px(FINE_HEIGHT))
                .p_3()
                .rounded(theme.radius)
                .bg(colors.background)
                .text_xs()
                .child(
                    "Some clips remove the background with Fine quality, and its model isn't on this computer yet. \
                     Download it, or set those clips to Fast.",
                )
                .child(fine_model(&self.project, project, window))
        });
        let (use_marks, playhead) = (project.export_marks, project.playhead);
        // Until HEVC has been tried, only what surely works.
        let known = project.export_formats.clone();
        let available = move |format: &ExportFormat| {
            if known.is_empty() { *format != ExportFormat::Hevc } else { known.contains(format) }
        };

        let project = self.project.clone();
        let picker = |set: Set| {
            let project = project.clone();
            move |index: usize, _: &mut Window, cx: &mut App| {
                project.update(cx, |project, cx| {
                    set(project, index);
                    cx.notify();
                })
            }
        };
        let row = |title: &'static str, content: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(28.))
                .child(div().flex_none().w(px(96.)).text_xs().text_color(colors.muted_foreground).child(title))
                .child(div().flex_1().min_w_0().child(content))
        };
        let select = |id: &'static str, labels: Vec<String>, chosen: Option<usize>, set: Set| {
            let labels: Vec<SelectOption> = labels.into_iter().map(Into::into).collect();
            Select::new(id, labels, chosen).on_pick(picker(set)).into_any_element()
        };

        let kind = KINDS.iter().position(|(_, _, formats)| formats.contains(&format)).unwrap_or(0);
        let tabs = KINDS.map(|(icon, name, _)| (icon, SharedString::from(name)));
        let mut rows = Vec::new();

        let video_rows = if KINDS[0].2.iter().filter(|format| available(format)).count() > 1 { 6_usize } else { 5 };
        let formats: Vec<ExportFormat> = KINDS[kind].2.iter().copied().filter(available).collect();
        if formats.len() > 1 {
            let labels: Vec<SharedString> = formats
                .iter()
                .map(|format| match format {
                    ExportFormat::Mp4 => "H.264 (plays anywhere)".into(),
                    ExportFormat::Hevc => "HEVC (smaller)".into(),
                    ExportFormat::M4a => "M4A (small)".into(),
                    ExportFormat::Wav => "WAV (lossless)".into(),
                    other => other.label().into(),
                })
                .collect();
            let chosen = formats.iter().position(|other| *other == format);
            let set: Set = Rc::new(move |project, index| project.export_output.format = formats[index]);
            rows.push(row("Format", segmented("format", &labels, chosen, window, picker(set)).into_any_element()));
        }

        let video = matches!(format, ExportFormat::Mp4 | ExportFormat::Hevc);
        if video || format == ExportFormat::Png {
            let labels = Resolution::ALL.map(|resolution| resolution.label().to_string()).to_vec();
            let chosen = Resolution::ALL.iter().position(|other| *other == options.resolution);
            let set: Set = Rc::new(|project, index| project.export_options.resolution = Resolution::ALL[index]);
            rows.push(row("Resolution", select("resolution", labels, chosen, set)));
        }
        if video {
            let labels = FRAME_RATES.map(|rate| match rate {
                Some(fps) => format!("{fps} fps"),
                None => format!("Same as video ({source_fps} fps)"),
            });
            let chosen = FRAME_RATES.iter().position(|other| *other == options.frame_rate);
            let set: Set = Rc::new(|project, index| project.export_options.frame_rate = FRAME_RATES[index]);
            rows.push(row("Frame rate", select("frame-rate", labels.to_vec(), chosen, set)));

            // One list: a quality, or exactly so many bits.
            let rates: Vec<u32> = VIDEO_BIT_RATES.into_iter().flatten().collect();
            let labels = ExportQuality::ALL.iter().map(|quality| quality.label().to_string());
            let labels = labels.chain(rates.iter().map(|rate| megabits(*rate))).collect();
            let chosen = match output.video_bit_rate {
                Some(rate) => rates.iter().position(|other| *other == rate).map(|at| at + ExportQuality::ALL.len()),
                None => ExportQuality::ALL.iter().position(|other| *other == options.quality),
            };
            let set: Set = Rc::new(move |project, index| match ExportQuality::ALL.get(index) {
                Some(quality) => {
                    project.export_options.quality = *quality;
                    project.export_output.video_bit_rate = None;
                }
                None => project.export_output.video_bit_rate = Some(rates[index - ExportQuality::ALL.len()]),
            });
            rows.push(row("Quality", select("quality", labels, chosen, set)));
        }
        if format == ExportFormat::Gif {
            let labels: Vec<SharedString> = GifSize::ALL.map(|size| size.label().into()).to_vec();
            let chosen = GifSize::ALL.iter().position(|other| *other == output.gif_size);
            let set: Set = Rc::new(|project, index| project.export_output.gif_size = GifSize::ALL[index]);
            rows.push(row("Size", segmented("gif-size", &labels, chosen, window, picker(set)).into_any_element()));
            let labels: Vec<SharedString> = GIF_FRAME_RATES.map(|rate| format!("{rate} fps").into()).to_vec();
            let chosen = GIF_FRAME_RATES.iter().position(|other| *other == output.gif_frame_rate);
            let set: Set = Rc::new(|project, index| project.export_output.gif_frame_rate = GIF_FRAME_RATES[index]);
            rows.push(row("Frame rate", segmented("gif-rate", &labels, chosen, window, picker(set)).into_any_element()));
        }
        if format.has_sound() && format != ExportFormat::Wav {
            let labels = AUDIO_BIT_RATES.map(|rate| format!("{} kb/s", rate / 1000)).to_vec();
            let chosen = AUDIO_BIT_RATES.iter().position(|other| *other == output.audio_bit_rate);
            let set: Set = Rc::new(|project, index| project.export_output.audio_bit_rate = AUDIO_BIT_RATES[index]);
            rows.push(row("Sound", select("sound-rate", labels, chosen, set)));
        }

        let words = |text: String| div().text_xs().child(text).into_any_element();
        rows.push(match marks {
            _ if format == ExportFormat::Png => {
                row("Frame", words(format!("At the playhead, {}", format_duration(playhead))))
            }
            Some((from, to)) => {
                let marked = format!("{} – {}", format_duration(from), format_duration(to));
                let set: Set = Rc::new(|project, index| project.export_marks = index == 1);
                let labels = ["Whole timeline".into(), marked.into()];
                row(
                    "Range",
                    segmented("range", &labels, Some(usize::from(use_marks)), window, picker(set)).into_any_element(),
                )
            }
            None => row("Range", words("Whole timeline (mark a part of it with I and O)".into())),
        });

        let (from, to) = output.span(duration);
        let length = format_duration(to - from);
        let size = file_size(bytes);
        let summary = match format {
            ExportFormat::Mp4 | ExportFormat::Hevc => format!(
                "{} × {} · {} fps · {length} · about {size}",
                settings.width, settings.height, settings.frame_rate
            ),
            ExportFormat::Gif => format!("{} fps · {length} · roughly {size}", output.gif_frame_rate),
            ExportFormat::Png => format!("{} × {}", settings.width, settings.height),
            ExportFormat::M4a | ExportFormat::Wav => format!("Stereo · {length} · about {size}"),
        };
        let summary = if slow { format!("{summary} · slow (Fine background)") } else { summary };

        let notice = codec_notice().filter(|_| format == ExportFormat::Mp4);
        // The tabs stay under the pointer when the kinds below them differ.
        let missing_rows = video_rows.saturating_sub(rows.len()) as f32 * 36.;
        let room = missing_rows + if notice.is_none() && codec_notice().is_some() { 30. } else { 0. }
            + if video_needs_fine && !needs_fine { FINE_HEIGHT + 16. } else { 0. };

        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div().rounded(theme.radius).bg(colors.background).child(icon_tabs(
                    "export-kind",
                    &tabs,
                    kind,
                    window,
                    picker(Rc::new(|project, index| project.export_output.format = KINDS[index].2[0])),
                )),
            )
            .child(div().flex().flex_col().gap_2().children(rows))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .rounded(theme.radius)
                    .bg(colors.background)
                    .text_xs()
                    .child(icon_view(Icon::Info, 14., colors.muted_foreground))
                    .child(div().flex_1().min_w_0().child(summary)),
            )
            .children(fine)
            .children(notice.map(|notice| {
                div().h(px(14.)).text_size(px(10.)).text_color(colors.muted_foreground).child(notice)
            }))
            .child(
                Button::new("export-go", "Export…")
                    .with_icon(Icon::Upload)
                    .size(ButtonSize::Large)
                    .full_width()
                    .disabled(needs_fine)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.with_project(cx, |project, cx| project.export(cx))
                    })),
            );
        let project = self.project.clone();
        dialog("export-backdrop", 480., room, "Export", content, window, move |_, cx| {
            project.update(cx, |project, cx| {
                project.export_dialog = false;
                cx.notify();
            })
        })
    }
}
