//! Passes the plugin host's log on to the server's.

use log::{Level, LevelFilter, Log, Metadata, Record};

struct Forward;

impl Log for Forward {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= Level::Info
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args();
        match record.level() {
            Level::Error => tracing::error!("{message}"),
            Level::Warn => tracing::warn!("{message}"),
            _ => tracing::info!("{message}"),
        }
    }

    fn flush(&self) {}
}

/// Takes the `log` crate's output, unless the embedding program does already.
pub fn forward() {
    if log::set_logger(&Forward).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
}
