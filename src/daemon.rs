//! The background capture loop: devices to chords to rollup rows.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::aggregate::Aggregator;
use crate::capture;
use crate::config::Config;
use crate::filter::Filter;
use crate::keymap::Interpreter;
use crate::paths::Paths;
use crate::pidfile::PidFile;
use crate::store::Store;

/// How often the loop wakes up to check for shutdown and flush deadlines.
const TICK: Duration = Duration::from_millis(500);

/// Runs the capture loop until a termination signal arrives.
pub fn run(paths: &Paths, config: &Config) -> Result<()> {
    paths.ensure_data_dir()?;
    let _pidfile = PidFile::acquire(&paths.pid_file)?;

    let mut interpreter = Interpreter::new(&config.capture)?;
    let filter = Filter::new(&config.privacy);
    let mut aggregator = Aggregator::new(config.storage.bucket_secs);

    let mut store = Store::open(&paths.database)?;
    store.set_meta("layout", &interpreter.layout_name())?;

    let shutdown = install_signal_handlers()?;
    let (tx, rx) = channel();
    let selection = config.capture.devices.clone();
    let capture = std::thread::Builder::new()
        .name("typetrace-capture".into())
        .spawn(move || capture::run(&selection, tx))
        .context("spawning capture thread")?;

    tracing::info!(layout = %interpreter.layout_name(), "typetrace daemon started");

    let flush_interval = Duration::from_secs(config.storage.flush_interval_secs.max(1));
    let mut last_flush = Instant::now();

    while !shutdown.load(Ordering::Relaxed) {
        match rx.recv_timeout(TICK) {
            Ok(event) => {
                if let Some(chord) = interpreter.feed(&event) {
                    let app = focused_app();
                    if filter.accepts(&chord, app.as_deref()) {
                        aggregator.record(chord, app, event.at);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                // Keep what was counted, then fail so the service manager restarts us.
                flush(&mut store, &mut aggregator)?;
                return match capture.join() {
                    Ok(Err(err)) => Err(err.context("capture backend stopped")),
                    _ => bail!("capture backend stopped unexpectedly"),
                };
            }
        }

        if last_flush.elapsed() >= flush_interval {
            flush(&mut store, &mut aggregator)?;
            last_flush = Instant::now();
        }
    }

    flush(&mut store, &mut aggregator)?;
    tracing::info!("typetrace daemon stopped");
    Ok(())
}

/// The focused application, once a provider exists.
///
/// Wayland exposes no portable way to query the active window; X11, KDE and
/// wlroots each need their own provider, and they attach here.
const fn focused_app() -> Option<String> {
    None
}

/// Writes buffered rows, doing nothing when nothing was recorded.
fn flush(store: &mut Store, aggregator: &mut Aggregator) -> Result<()> {
    let rows = aggregator.drain();
    if rows.is_empty() {
        return Ok(());
    }
    tracing::debug!(rows = rows.len(), "flushing rollup");
    store.write_rollup(&rows, now_secs())
}

/// Current wall-clock time in seconds since the Unix epoch.
pub fn now_secs() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Arms SIGINT and SIGTERM to set the returned shutdown flag.
fn install_signal_handlers() -> Result<Arc<AtomicBool>> {
    let flag = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(&flag))
            .context("registering signal handler")?;
    }
    Ok(flag)
}
