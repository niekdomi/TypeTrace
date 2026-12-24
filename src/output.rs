use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::{Context, Result};

/// Writes text to a file or to standard output.
///
/// # Arguments
/// * `text` - The complete text to write.
/// * `path` - File to create or replace, or `None` for standard output.
///
/// # Returns
/// An error when writing fails. A pipe closed by its reader, such as `head`,
/// counts as success.
pub fn write_text(text: &str, path: Option<&Path>) -> Result<()> {
    if let Some(path) = path {
        std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
        eprintln!("Wrote {}", path.display());
        return Ok(());
    }
    let mut stdout = std::io::stdout();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(error) if error.kind() != ErrorKind::BrokenPipe => {
            Err(error).context("writing to standard output")
        }
        _ => Ok(()),
    }
}

pub fn percentage(part: i64, total: i64) -> f64 {
    100.0 * part as f64 / total.max(1) as f64
}
