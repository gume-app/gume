//! Models downloaded on first use: always one exact upload, checked against
//! its SHA-256 before anything reads it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use flume::RecvTimeoutError;

use sha2::{Digest, Sha256};

/// Longer than this without a byte and the connection is given up.
const STALLED: Duration = Duration::from_secs(30);
/// How often a waiting download looks whether it was cancelled.
const GLANCE: Duration = Duration::from_millis(100);

/// What arrives of a file, piece by piece, until the sender is gone.
type Pieces = flume::Receiver<Result<Vec<u8>, String>>;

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
        self.receive(self.fetch(), &self.path(), cancel, progress)
    }

    fn fetch(&self) -> Pieces {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(STALLED))
            .timeout_recv_response(Some(STALLED))
            // Of all of it: only so that a reader left behind ends one day.
            .timeout_recv_body(Some(Duration::from_secs(4 * 3600)))
            .build()
            .into();
        let (url, what) = (self.url.clone(), self.what);
        read_apart(move || match agent.get(&url).call() {
            Ok(response) => Ok(response.into_body().into_reader()),
            Err(error) => Err(format!("Could not download the {what}: {error}")),
        })
    }

    fn receive(
        &self,
        pieces: Pieces,
        path: &Path,
        cancel: &AtomicBool,
        progress: impl FnMut(f32),
    ) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().expect("models dir"))
            .map_err(|error| format!("Could not create the models folder: {error}"))?;
        clear_abandoned(path);
        let partial = own_partial(path);
        let result = self.write(pieces, &partial, cancel, progress).and_then(|()| {
            // Another download, or another copy of the app, may have been
            // first and be using it already.
            match std::fs::rename(&partial, path) {
                Err(error) if !path.metadata().is_ok_and(|meta| meta.len() == self.size) => Err(self.unsaved(error)),
                _ => Ok(()),
            }
        });
        let _ = std::fs::remove_file(&partial);
        result
    }

    fn write(
        &self,
        pieces: Pieces,
        partial: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(f32),
    ) -> Result<(), String> {
        let mut file = std::fs::File::create(partial).map_err(|error| self.unsaved(error))?;
        let mut hasher = Sha256::new();
        let mut received: u64 = 0;
        let mut last_report = 0;
        let mut last_piece = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("Cancelled".into());
            }
            let piece = match pieces.recv_timeout(GLANCE) {
                Ok(piece) => piece?,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) if last_piece.elapsed() > STALLED => {
                    return Err("Download interrupted: the connection stopped answering".into());
                }
                Err(RecvTimeoutError::Timeout) => continue,
            };
            last_piece = Instant::now();
            hasher.update(&piece);
            file.write_all(&piece).map_err(|error| self.unsaved(error))?;
            received += piece.len() as u64;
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

/// Reads on a thread of its own, since a read can't be interrupted: whoever
/// waits for the pieces can stop at any time, and the thread ends with the
/// next one.
fn read_apart<R: Read>(open: impl FnOnce() -> Result<R, String> + Send + 'static) -> Pieces {
    let (sender, pieces) = flume::bounded(16);
    let read = move || {
        let mut reader = match open() {
            Ok(reader) => reader,
            Err(error) => return drop(sender.send(Err(error))),
        };
        let mut buffer = vec![0u8; 1 << 16];
        loop {
            let piece = match reader.read(&mut buffer) {
                Ok(0) => return,
                Ok(count) => Ok(buffer[..count].to_vec()),
                Err(error) => Err(format!("Download interrupted: {error}")),
            };
            if sender.send(piece).is_err() {
                return;
            }
        }
    };
    std::thread::Builder::new().name("model-reader".into()).spawn(read).expect("failed to start a download thread");
    pieces
}

/// A name for what has arrived so far that no other download has, in this
/// or another copy of the app.
fn own_partial(path: &Path) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    path.with_extension(format!("{}-{}.part", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)))
}

/// Deletes what downloads of this file left when the app was closed or
/// crashed: one still going writes far more often than this.
fn clear_abandoned(path: &Path) {
    let (Some(folder), Some(stem)) = (path.parent(), path.file_stem()) else { return };
    let start = format!("{}.", stem.to_string_lossy());
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let age = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
        if name.starts_with(&start) && name.ends_with(".part") && age.is_some_and(|age| age > STALLED * 10) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abc() -> ModelFile {
        ModelFile {
            what: "test model",
            url: String::new(),
            file: "model.bin",
            size: 3,
            // Of "abc".
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        }
    }

    fn arriving(bytes: &'static [u8]) -> Pieces {
        read_apart(move || Ok(bytes))
    }

    #[test]
    fn only_the_right_file_is_kept() {
        let folder = std::env::temp_dir().join(format!("opencut-download-{}", std::process::id()));
        let path = folder.join("model.bin");
        let model = abc();
        let (go, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        let error = model.receive(arriving(b"abd"), &path, &go, |_| {}).unwrap_err();
        assert!(error.contains("test model is damaged"), "{error}");
        assert_eq!(model.receive(arriving(b"abc"), &path, &stop, |_| {}).unwrap_err(), "Cancelled");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "nothing is left behind");
        model.receive(arriving(b"abc"), &path, &go, |_| {}).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(folder);
    }
    #[test]
    fn a_cancelled_download_leaves_at_once_and_alone() {
        let folder = std::env::temp_dir().join(format!("opencut-downloads-{}", std::process::id()));
        let path = folder.join("model.bin");
        let (model, stop) = (abc(), AtomicBool::new(false));
        let (first, first_pieces) = flume::unbounded();
        let (second, second_pieces) = flume::unbounded();
        let parts = || std::fs::read_dir(&folder).map_or(0, |entries| entries.count());
        let wait_for = |count| {
            let start = Instant::now();
            while parts() != count && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(parts(), count);
        };
        std::thread::scope(|scope| {
            // Its server says nothing more, but doesn't hang up either.
            let stalled = scope.spawn(|| model.receive(first_pieces, &path, &stop, |_| {}));
            first.send(Ok(b"a".to_vec())).unwrap();
            wait_for(1);
            let going = scope.spawn(|| model.receive(second_pieces, &path, &AtomicBool::new(false), |_| {}));
            second.send(Ok(b"ab".to_vec())).unwrap();
            wait_for(2);
            stop.store(true, Ordering::SeqCst);
            assert_eq!(stalled.join().unwrap().unwrap_err(), "Cancelled");
            second.send(Ok(b"c".to_vec())).unwrap();
            drop(second);
            going.join().unwrap().unwrap();
        });
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(parts(), 1);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn only_abandoned_leftovers_are_cleared() {
        let folder = std::env::temp_dir().join(format!("opencut-leftovers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let hours_ago = std::time::SystemTime::now() - Duration::from_secs(7200);
        for (name, old) in [("model.part", true), ("model.7-0.part", true), ("model.8-0.part", false), ("other.part", true)] {
            let file = std::fs::File::create(folder.join(name)).unwrap();
            if old {
                file.set_modified(hours_ago).unwrap();
            }
        }
        clear_abandoned(&folder.join("model.bin"));
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["model.8-0.part", "other.part"]);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn it_comes_from_a_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let model = ModelFile { url: format!("http://{}/model", server.local_addr().unwrap()), ..abc() };
        let folder = std::env::temp_dir().join(format!("opencut-server-{}", std::process::id()));
        let path = folder.join("model.bin");
        let go = AtomicBool::new(false);
        let answer = |answer: &[u8]| {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            stream.write_all(answer).unwrap();
        };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                answer(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                answer(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nab");
                answer(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc");
            });
            let get = || model.receive(model.fetch(), &path, &go, |_| {});
            let missing = get().unwrap_err();
            assert!(missing.starts_with("Could not download the test model") && missing.contains("404"), "{missing}");
            let cut = get().unwrap_err();
            assert!(cut.starts_with("Download interrupted"), "{cut}");
            get().unwrap();
        });
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(folder);
    }
}
