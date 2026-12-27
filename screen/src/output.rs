//! Writes picture and sound from their own threads, so neither can hold up the other.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The process ends with this code when nobody reads us any more.
pub const LOST: i32 = 3;
const PATIENCE: Duration = Duration::from_secs(30);

pub struct Pipe {
    tx: Option<SyncSender<Vec<u8>>>,
    back: Receiver<Vec<u8>>,
    thread: Option<JoinHandle<()>>,
    name: &'static str,
}

static STOPPING: AtomicBool = AtomicBool::new(false);

/// Ends the program, taking our children along.
pub fn quit(code: i32) -> ! {
    STOPPING.store(true, Ordering::SeqCst);
    crate::source::stop_children();
    std::process::exit(code)
}

impl Pipe {
    pub fn open(path: &Path, name: &'static str, queue: usize) -> Result<Pipe, String> {
        let file: Box<dyn Write + Send> = if path == Path::new("-") {
            Box::new(std::io::stdout())
        } else {
            let mut o = std::fs::OpenOptions::new();
            o.write(true);
            if !path.starts_with("/dev") {
                o.create(true).truncate(true);
            }
            let f = o.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            #[cfg(target_os = "linux")]
            // SAFETY: plain fcntl on an open descriptor; failure is harmless.
            unsafe {
                use std::os::fd::AsRawFd;
                libc::fcntl(f.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20);
            }
            Box::new(f)
        };
        let (tx, rx) = sync_channel::<Vec<u8>>(queue);
        let (give, back) = sync_channel(queue + 2);
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut file = file;
                for buf in rx {
                    if let Err(e) = file.write_all(&buf) {
                        if !STOPPING.load(Ordering::SeqCst) {
                            eprintln!("{name}: {e}");
                            quit(LOST);
                        }
                        return;
                    }
                    let _ = give.try_send(buf);
                }
                let _ = file.flush();
            })
            .map_err(|e| e.to_string())?;
        Ok(Pipe { tx: Some(tx), back, thread: Some(thread), name })
    }

    /// An empty or used buffer to fill.
    pub fn buffer(&self) -> Vec<u8> {
        self.back.try_recv().unwrap_or_default()
    }

    /// Waits while the reader is busy, but not for ever.
    pub fn send(&self, mut buf: Vec<u8>) {
        let start = Instant::now();
        while let Err(e) = self.tx.as_ref().unwrap().try_send(buf) {
            match e {
                TrySendError::Full(b) if start.elapsed() < PATIENCE => buf = b,
                _ => {
                    eprintln!("{}: nobody is reading", self.name);
                    quit(LOST);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn close(mut self) {
        drop(self.tx.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
