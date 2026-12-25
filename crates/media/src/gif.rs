use std::path::Path;

use ffmpeg::format::Pixel;
use ffmpeg::{Rational, codec, encoder, format};
use ffmpeg_next as ffmpeg;

use crate::{Error, init};

/// GIF times are in hundredths of a second.
const TIME_BASE: Rational = Rational(1, 100);

/// Writes a GIF that repeats forever. Every frame gets its own 256 colors,
/// with a fixed dither pattern so still parts of the picture stay still.
pub struct GifEncoder {
    output: format::context::Output,
    encoder: encoder::Video,
    size: (u32, u32),
    fps: u32,
    frame_index: i64,
}

impl GifEncoder {
    pub fn create(path: &Path, size: (u32, u32), fps: u32) -> Result<Self, Error> {
        init();
        let codec = encoder::find(codec::Id::GIF).ok_or(ffmpeg::Error::EncoderNotFound)?;
        let mut output = format::output_as(path, "gif")?;
        let mut video = codec::context::Context::new_with_codec(codec).encoder().video()?;
        video.set_width(size.0);
        video.set_height(size.1);
        video.set_format(Pixel::PAL8);
        video.set_time_base(TIME_BASE);
        let encoder = video.open_as(codec)?;
        let mut stream = output.add_stream(codec)?;
        stream.set_time_base(TIME_BASE);
        stream.set_parameters(&encoder);
        output.write_header()?;
        // Players show anything faster than 50 a second far too slowly.
        Ok(Self { output, encoder, size, fps: fps.clamp(1, 50), frame_index: 0 })
    }

    /// Adds the next frame: tightly packed BGRA at the output size.
    pub fn write_video(&mut self, bgra: &[u8]) -> Result<(), Error> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let palette = palette(bgra);
        let mut frame = ffmpeg::frame::Video::new(Pixel::PAL8, self.size.0, self.size.1);
        // SAFETY: a PAL8 frame has its 256 colors, a u32 each, as plane 1.
        unsafe {
            let colors = (*frame.as_mut_ptr()).data[1].cast::<u32>();
            for index in 0..256 {
                let [b, g, r] = palette.get(index).copied().unwrap_or_default();
                colors.add(index).write_unaligned(u32::from_be_bytes([255, r, g, b]));
            }
        }
        let stride = frame.stride(0);
        let data = frame.data_mut(0);
        // The nearest color of each 5-bit-per-channel color, once asked for.
        let mut nearest = vec![u16::MAX; 1 << 15];
        for y in 0..height {
            let row = &bgra[y * width * 4..(y + 1) * width * 4];
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                let nudge = DITHER[y % 4][x % 4];
                let color = [0, 1, 2].map(|c| (i32::from(pixel[c]) + nudge).clamp(0, 255) as u8);
                let slot = &mut nearest[key(color)];
                if *slot == u16::MAX {
                    *slot = closest(&palette, color) as u16;
                }
                data[y * stride + x] = *slot as u8;
            }
        }
        frame.set_pts(Some(self.time()));
        self.frame_index += 1;
        self.encoder.send_frame(&frame)?;
        self.drain()
    }

    /// Hundredths of a second where the next frame starts.
    fn time(&self) -> i64 {
        (self.frame_index * 100 + i64::from(self.fps) / 2) / i64::from(self.fps)
    }

    fn drain(&mut self) -> Result<(), Error> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(0);
            if packet.duration() == 0 {
                packet.set_duration(100 / i64::from(self.fps));
            }
            packet.write_interleaved(&mut self.output)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), Error> {
        self.encoder.send_eof()?;
        self.drain()?;
        self.output.write_trailer()
    }
}

/// Spreads the rounding to 256 colors over 4x4 pixels.
const DITHER: [[i32; 4]; 4] = [[-7, 1, -5, 3], [5, -3, 7, -1], [-4, 4, -6, 2], [8, 0, 6, -2]];

fn key([b, g, r]: [u8; 3]) -> usize {
    (usize::from(b >> 3) << 10) | (usize::from(g >> 3) << 5) | usize::from(r >> 3)
}

fn closest(palette: &[[u8; 3]], color: [u8; 3]) -> usize {
    let distance = |other: &[u8; 3]| {
        // The eye tells greens apart best and blues worst.
        [2, 4, 3].iter().enumerate().map(|(c, weight)| weight * (i32::from(other[c]) - i32::from(color[c])).pow(2)).sum::<i32>()
    };
    (0..palette.len()).min_by_key(|&index| distance(&palette[index])).unwrap_or(0)
}

/// Up to 256 colors for a frame: its colors split again and again, each
/// time the group with the widest spread, at its middle (median cut).
fn palette(bgra: &[u8]) -> Vec<[u8; 3]> {
    // How often each 5-bit-per-channel color is there, and their sum.
    let mut counts = vec![(0u64, [0u64; 3]); 1 << 15];
    for pixel in bgra.chunks_exact(4) {
        let entry = &mut counts[key([pixel[0], pixel[1], pixel[2]])];
        entry.0 += 1;
        (0..3).for_each(|c| entry.1[c] += u64::from(pixel[c]));
    }
    type Color = ([u8; 3], u64);
    let mut colors: Vec<Color> = counts
        .into_iter()
        .filter(|entry| entry.0 > 0)
        .map(|(count, sum)| (sum.map(|sum| (sum / count) as u8), count))
        .collect();
    let total = |part: &[Color]| part.iter().map(|color| color.1).sum::<u64>();
    // The channel a group spreads over most, and how much that matters.
    let spread = |part: &[Color]| {
        let (channel, width) = (0..3)
            .map(|c| {
                let values = part.iter().map(|color| color.0[c]);
                (c, values.clone().max().unwrap_or(0) - values.min().unwrap_or(0))
            })
            .max_by_key(|&(_, width)| width)
            .expect("three channels");
        (channel, u64::from(width) * u64::from(width) * total(part).isqrt())
    };
    let mut groups = vec![(0..colors.len(), spread(&colors))];
    while groups.len() < 256 {
        let Some(widest) = (0..groups.len()).max_by_key(|&index| groups[index].1.1) else {
            break;
        };
        let (range, (channel, weight)) = groups[widest].clone();
        if weight == 0 {
            break;
        }
        let part = &mut colors[range.clone()];
        part.sort_by_key(|color| color.0[channel]);
        let half = total(part) / 2;
        let mut seen = 0;
        let cut = part.iter().position(|color| {
            seen += color.1;
            seen > half
        });
        let cut = range.start + cut.unwrap_or(0).clamp(1, part.len() - 1);
        groups[widest] = (range.start..cut, spread(&colors[range.start..cut]));
        groups.push((cut..range.end, spread(&colors[cut..range.end])));
    }
    groups
        .into_iter()
        .filter(|(range, _)| !range.is_empty())
        .map(|(range, _)| {
            let part = &colors[range];
            let total = total(part);
            [0, 1, 2].map(|c| (part.iter().map(|color| u64::from(color.0[c]) * color.1).sum::<u64>() / total) as u8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gradient_survives_256_colors() {
        let (width, height) = (128u32, 64u32);
        let frame = |shift: u32| -> Vec<u8> {
            (0..width * height)
                .flat_map(|i| [((i % width + shift) * 2).min(255) as u8, (i / width * 4) as u8, 60, 255])
                .collect()
        };
        let path = std::env::temp_dir().join(format!("gume-{}.gif", std::process::id()));
        let mut gif = GifEncoder::create(&path, (width, height), 15).unwrap();
        for index in 0..15 {
            gif.write_video(&frame(index)).unwrap();
        }
        gif.finish().unwrap();
        let mut decoder = crate::VideoDecoder::open(&path, width, height).unwrap();
        let shown = decoder.frame_at(0.01).unwrap().unwrap();
        let off: i64 = shown.bgra.iter().zip(&frame(0)).map(|(a, b)| i64::from(a.abs_diff(*b))).sum();
        assert!(off / i64::from(width * height * 4) < 8, "{off}");
        let info = crate::probe(&path).unwrap();
        assert!((info.duration - 1.0).abs() < 0.05, "{}", info.duration);
        let _ = std::fs::remove_file(path);
    }
}
