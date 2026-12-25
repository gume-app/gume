//! Where voice-overs go, and the WAV writer behind them and WAV export.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// A free name for a new voice-over, in the app data folder (made if
/// needed).
pub fn new_recording() -> Result<PathBuf, String> {
    let folder = crate::paths::app_data_dir().join("recordings");
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("Could not create the recordings folder: {error}"))?;
    Ok(crate::paths::unused(folder.join("Voice-over.wav")))
}

/// Writes a 16-bit WAV.
pub struct WavWriter {
    file: BufWriter<File>,
    /// Bytes of sound written.
    size: u64,
    /// Bytes of one sample of every channel.
    frame: u16,
}

const HEADER: u32 = 44;

impl WavWriter {
    pub fn create(path: &Path, rate: u32, channels: u16) -> std::io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        let frame = channels * 2;
        file.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        file.write_all(&1u16.to_le_bytes())?; // plain samples
        file.write_all(&channels.to_le_bytes())?;
        file.write_all(&rate.to_le_bytes())?;
        file.write_all(&(rate * u32::from(frame)).to_le_bytes())?;
        file.write_all(&frame.to_le_bytes())?;
        file.write_all(&16u16.to_le_bytes())?;
        file.write_all(b"data\0\0\0\0")?;
        Ok(Self { file, size: 0, frame })
    }

    /// Adds interleaved samples.
    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        // The format counts bytes in 32 bits: about 6 hours of stereo.
        let size = self.size + samples.len() as u64 * 2;
        if size > u64::from(u32::MAX - HEADER) {
            return Err(std::io::Error::other("a WAV file can't be larger than 4 GB"));
        }
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            self.file.write_all(&value.to_le_bytes())?;
        }
        self.size = size;
        Ok(())
    }

    /// Fills in the sizes. Without it the file has a header saying "empty".
    pub fn finish(mut self) -> std::io::Result<()> {
        write_sizes(&mut self.file, self.size as u32)?;
        self.file.flush()
    }

    /// Closes the file after a failed write (a full disk), keeping the
    /// sound that did fit. Gives how many bytes of it there are.
    pub fn rescue(self) -> std::io::Result<u64> {
        // What is still waiting for the disk won't fit either.
        let (mut file, _) = self.file.into_parts();
        let fit = file.metadata()?.len().saturating_sub(u64::from(HEADER)).min(self.size);
        let size = fit - fit % u64::from(self.frame);
        write_sizes(&mut file, size as u32)?;
        Ok(size)
    }
}

fn write_sizes(file: &mut (impl Write + Seek), size: u32) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(4))?;
    file.write_all(&(size + HEADER - 8).to_le_bytes())?;
    file.seek(SeekFrom::Start(u64::from(HEADER) - 4))?;
    file.write_all(&size.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_fit_on_a_full_disk_is_kept() {
        let path = std::env::temp_dir().join(format!("gume-rescue-{}.wav", std::process::id()));
        let mut wav = WavWriter::create(&path, 48_000, 2).unwrap();
        for _ in 0..480 {
            wav.write(&[0.5; 200]).unwrap();
        }
        // The last few kilobytes never left the buffer.
        let kept = wav.rescue().unwrap();
        assert!(kept > 96_000 * 3 / 2 && kept < 192_000 && kept % 4 == 0, "{kept}");
        let info = media::probe(&path).unwrap();
        assert!((info.duration - kept as f64 / 192_000.0).abs() < 0.01, "{}", info.duration);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn writes_a_wav_that_reads_back() {
        let path = std::env::temp_dir().join(format!("gume-wav-{}.wav", std::process::id()));
        let mut wav = WavWriter::create(&path, 44_100, 1).unwrap();
        wav.write(&vec![0.5; 44_100]).unwrap();
        wav.finish().unwrap();
        let info = media::probe(&path).unwrap();
        assert!(info.has_audio && info.video.is_none());
        assert!((info.duration - 1.0).abs() < 0.01, "{}", info.duration);
        let mut decoder = media::AudioDecoder::open(&path, 44_100).unwrap();
        let samples = decoder.next_samples().unwrap().unwrap();
        assert!((samples[200].abs() - 0.5).abs() < 0.2, "{}", samples[200]);
        let _ = std::fs::remove_file(path);
    }
}
