use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::aggregate::Aggregator;
use crate::capture::{self, CaptureEvent};
use crate::config::Config;
use crate::keymap::Interpreter;
use crate::paths::Paths;
use crate::pidfile::PidFile;
use crate::store::Store;

const SHUTDOWN_CHECK_INTERVAL: Duration = Duration::from_millis(500);

/// Records key presses until SIGINT or SIGTERM arrives.
///
/// # Arguments
/// * `paths` - Where the database and the pid file live.
/// * `config` - What to capture, what may be recorded and how often to write.
///
/// # Returns
/// `Ok` after a requested shutdown, or an error when capturing or writing fails.
pub fn run(paths: &Paths, config: &Config) -> Result<()> {
    paths.create_data_directory()?;
    let _pid_file = PidFile::acquire(&paths.pid_file)?;
    Store::open(&paths.database)?;

    let mut interpreter = Interpreter::new(&config.capture)?;
    let mut aggregator = Aggregator::default();
    let layout_name = interpreter.layout_name();

    let shutdown_requested = install_signal_handlers()?;
    let (event_sender, event_receiver) = channel();
    let device_selection = config.capture.devices.clone();
    let capture_thread = std::thread::Builder::new()
        .name("typetrace-capture".into())
        .spawn(move || capture::run(&device_selection, event_sender))
        .context("spawning capture thread")?;

    eprintln!("typetrace daemon started, layout {layout_name}");

    let flush_interval = Duration::from_secs(config.storage.flush_interval_secs.max(1));
    let mut last_flush = Instant::now();

    while !shutdown_requested.load(Ordering::Relaxed) {
        match event_receiver.recv_timeout(SHUTDOWN_CHECK_INTERVAL) {
            Ok(CaptureEvent::Detached { device_id }) => interpreter.release_device(device_id),
            Ok(CaptureEvent::Key(event)) => {
                if let Some(chord) = interpreter.feed(&event)
                    && config.privacy.allows(chord.modifiers)
                {
                    aggregator.record(chord, event.pressed_at);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                flush(paths, &mut aggregator, &layout_name)?;
                return match capture_thread.join() {
                    Ok(Err(error)) => Err(error.context("capture backend stopped")),
                    _ => bail!("capture backend stopped unexpectedly"),
                };
            }
        }

        if last_flush.elapsed() >= flush_interval {
            flush(paths, &mut aggregator, &layout_name)?;
            last_flush = Instant::now();
        }
    }

    flush(paths, &mut aggregator, &layout_name)?;
    eprintln!("typetrace daemon stopped");
    Ok(())
}

fn flush(paths: &Paths, aggregator: &mut Aggregator, layout_name: &str) -> Result<()> {
    let rows = aggregator.drain();
    if rows.is_empty() {
        return Ok(());
    }
    paths.create_data_directory()?;
    Store::open(&paths.database)?.write_rollup(&rows, layout_name, now_seconds())
}

pub fn now_seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Arranges for SIGINT and SIGTERM to request a shutdown.
///
/// # Returns
/// A flag that becomes `true` once either signal arrives.
fn install_signal_handlers() -> Result<Arc<AtomicBool>> {
    let shutdown_requested = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(&shutdown_requested))
            .context("registering signal handler")?;
    }
    Ok(shutdown_requested)
}
