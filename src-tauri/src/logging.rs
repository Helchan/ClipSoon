//! Minimal rotating logger (1 MB × 2 backups) shared by every thread.
//!
//! The previous Python implementation wrote `logs/clipsoon.log`; keeping the
//! same location makes support easier after the rewrite.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 1_000_000;
const BACKUPS: usize = 2;

struct Logger {
    path: PathBuf,
    file: Mutex<File>,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Initialize logging inside `<data_dir>/logs`; subsequent calls are ignored.
pub fn init(data_dir: &Path) {
    if LOGGER.get().is_some() {
        return;
    }
    let directory = data_dir.join("logs");
    if std::fs::create_dir_all(&directory).is_err() {
        return;
    }
    let path = directory.join("clipsoon.log");
    let Ok(file) = open_append(&path) else {
        return;
    };
    let _ = LOGGER.set(Logger {
        path,
        file: Mutex::new(file),
    });
}

fn open_append(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

/// Append one timestamped line; rotates before exceeding the size cap.
pub fn write(message: &str) {
    let Some(logger) = LOGGER.get() else {
        return;
    };
    let Ok(mut file) = logger.file.lock() else {
        return;
    };
    let size = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    if size >= MAX_BYTES {
        rotate(logger, &mut file);
    }
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let _ = writeln!(file, "{timestamp} {message}");
    let _ = file.flush();
}

fn rotate(logger: &Logger, file: &mut File) {
    for index in (1..=BACKUPS).rev() {
        let from = if index == 1 {
            logger.path.clone()
        } else {
            logger.path.with_extension(format!("log.{}", index - 1))
        };
        let to = logger.path.with_extension(format!("log.{index}"));
        if index == BACKUPS {
            let _ = std::fs::remove_file(&to);
        }
        let _ = std::fs::rename(&from, &to);
    }
    if let Ok(reopened) = open_append(&logger.path) {
        *file = reopened;
    }
}

pub fn info(message: impl std::fmt::Display) {
    write(&format!("INFO  {message}"));
}

pub fn warn(message: impl std::fmt::Display) {
    write(&format!("WARN  {message}"));
}

pub fn error(message: impl std::fmt::Display) {
    write(&format!("ERROR {message}"));
}
