//! Models downloaded on first use: always one exact upload, checked against
//! its SHA-256 before anything reads it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

/// A model's file, where it is downloaded from and what it must be.
pub(crate) struct ModelFile {
    /// What messages call it: "speech model".
    pub what: &'static str,
    /// An exact revision, so the checksum never goes stale.
    pub url: String,
    /// Its name in the models folder.
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl ModelFile {
    /// Where it is kept, in the app data folder.
    pub fn path(&self) -> PathBuf {
        crate::paths::app_data_dir().join("models").join(self.file)
    }

    pub fn megabytes(&self) -> u64 {
        self.size / 1_000_000
    }

    pub fn is_downloaded(&self) -> bool {
        self.path().metadata().is_ok_and(|meta| meta.len() == self.size)
    }

    /// Fetches it, telling `progress` how far it is (0 to 1). It only gets
    /// its own name once whole and checked.
    pub fn download(&self, cancel: &AtomicBool, progress: impl FnMut(f32)) -> Result<(), String> {
        let response = ureq::get(&self.url)
            .call()
            .map_err(|error| format!("Could not download the {}: {error}", self.what))?;
        self.receive(response.into_body().into_reader(), &self.path(), cancel, progress)
    }

    fn receive(
        &self,
        reader: impl Read,
        path: &Path,
        cancel: &AtomicBool,
        progress: impl FnMut(f32),
    ) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().expect("models dir"))
            .map_err(|error| format!("Could not create the models folder: {error}"))?;
        let partial = path.with_extension("part");
        let result = self.write(reader, &partial, cancel, progress);
        if result.is_err() {
            let _ = std::fs::remove_file(&partial);
            return result;
        }
        std::fs::rename(&partial, path).map_err(|error| self.unsaved(error))
    }

    fn write(
        &self,
        mut reader: impl Read,
        partial: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(f32),
    ) -> Result<(), String> {
        let mut file = std::fs::File::create(partial).map_err(|error| self.unsaved(error))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1 << 16];
        let mut received: u64 = 0;
        let mut last_report = 0;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("Cancelled".into());
            }
            let count = reader
                .read(&mut buffer)
                .map_err(|error| format!("Download interrupted: {error}"))?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
            file.write_all(&buffer[..count]).map_err(|error| self.unsaved(error))?;
            received += count as u64;
            if received - last_report > 1 << 20 {
                last_report = received;
                progress(received as f32 / self.size as f32);
            }
        }
        let digest = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        if digest != self.sha256 {
            return Err(format!("The downloaded {} is damaged (checksum mismatch); try again", self.what));
        }
        Ok(())
    }

    fn unsaved(&self, error: std::io::Error) -> String {
        format!("Could not save the {}: {error}", self.what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_file_is_kept() {
        let folder = std::env::temp_dir().join(format!("opencut-download-{}", std::process::id()));
        let path = folder.join("model.bin");
        let model = ModelFile {
            what: "test model",
            url: String::new(),
            file: "model.bin",
            size: 3,
            // Of "abc".
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        let error = model.receive(&b"abd"[..], &path, &go, |_| {}).unwrap_err();
        assert!(error.contains("test model is damaged"), "{error}");
        assert_eq!(model.receive(&b"abc"[..], &path, &stop, |_| {}).unwrap_err(), "Cancelled");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "nothing is left behind");
        model.receive(&b"abc"[..], &path, &go, |_| {}).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(folder);
    }
}
