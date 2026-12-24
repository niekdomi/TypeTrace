//! Command-line surface.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Track keyboard shortcut usage in the background.
#[derive(Debug, Parser)]
#[command(name = "typetrace", version, about, long_about = None)]
pub struct Cli {
    /// Override the configuration file location.
    #[arg(long, global = true, env = "TYPETRACE_CONFIG")]
    pub config: Option<PathBuf>,

    /// Increase log verbosity.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the capture loop in the foreground.
    Daemon,

    /// List keyboards and show which ones are being read.
    Devices,

    /// Diagnose permissions, layout and service setup.
    Doctor,

    /// Print every key event and how it is interpreted, without recording.
    Monitor(MonitorArgs),

    /// Show the most used keys or shortcuts.
    #[command(alias = "top")]
    Stats(StatsArgs),

    /// Write recorded counts to stdout or a file.
    Export(ExportArgs),

    /// Manage the background service and device permissions.
    #[command(subcommand)]
    Service(ServiceCommand),

    /// Inspect the configuration file.
    #[command(subcommand)]
    Config(ConfigCommand),
}

/// Arguments for the live interpretation view.
#[derive(Debug, Args, Clone)]
pub struct MonitorArgs {
    /// Only show events that produce a chord.
    #[arg(long)]
    pub chords: bool,
}

/// Window and application filters shared by every reporting command.
#[derive(Debug, Args, Clone)]
pub struct FilterArgs {
    /// Reporting window, as a friendly duration such as `7d` or `12h`.
    #[arg(long, default_value = "7d")]
    pub since: String,

    /// Restrict the report to applications matching this substring.
    #[arg(long)]
    pub app: Option<String>,

    /// Combine held modifiers into the key they modify, and show only those.
    #[arg(long)]
    pub chords: bool,
}

/// Arguments for the on-screen reports.
#[derive(Debug, Args, Clone)]
pub struct StatsArgs {
    #[command(flatten)]
    pub filters: FilterArgs,

    /// Maximum number of rows to show.
    #[arg(long, default_value_t = 20)]
    pub limit: u32,
}

/// Arguments for `typetrace export`.
#[derive(Debug, Args, Clone)]
pub struct ExportArgs {
    /// Output format.
    #[arg(value_enum)]
    pub format: ExportFormat,

    #[command(flatten)]
    pub filters: FilterArgs,

    /// Maximum number of rows to write; every row is written by default.
    #[arg(long)]
    pub limit: Option<u32>,

    /// Write to this file instead of stdout.
    #[arg(short, long)]
    pub output: Option<PathBuf>,
}

/// Output formats understood by `typetrace export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    /// A JSON array of objects.
    Json,
    /// One JSON object per line, for streaming into jq or a data pipeline.
    Jsonl,
    /// Comma-separated values with a header row.
    Csv,
    /// Tab-separated values, for awk and cut.
    Tsv,
    /// A Markdown table, for pasting into notes or an issue.
    Markdown,
    /// A self-contained HTML report with a keyboard heatmap.
    Html,
}

#[derive(Debug, Subcommand)]
pub enum ServiceCommand {
    /// Write a user-level service unit for the current platform.
    Install,

    /// Remove the service unit.
    Uninstall,

    /// Show whether the daemon is running.
    Status,

    /// Print the udev rule that grants read access to keyboards.
    UdevRule,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the configuration file location.
    Path,

    /// Write a configuration file containing the current defaults.
    Init,

    /// Print the effective configuration.
    Show,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn stats_defaults_to_a_week() {
        let cli = Cli::parse_from(["typetrace", "stats"]);
        let Command::Stats(args) = cli.command else {
            panic!("expected stats")
        };
        assert_eq!(args.filters.since, "7d");
        assert_eq!(args.limit, 20);
    }

    #[test]
    fn top_is_an_alias_for_stats() {
        let cli = Cli::parse_from(["typetrace", "top"]);
        assert!(matches!(cli.command, Command::Stats(_)));
    }

    #[test]
    fn export_is_unlimited_by_default() {
        let cli = Cli::parse_from(["typetrace", "export", "json"]);
        let Command::Export(args) = cli.command else {
            panic!("expected export")
        };
        assert_eq!(args.format, ExportFormat::Json);
        assert!(args.limit.is_none());
        assert!(args.output.is_none());
    }

    #[test]
    fn export_accepts_filters_and_an_output_file() {
        let cli = Cli::parse_from([
            "typetrace",
            "export",
            "csv",
            "--since",
            "30d",
            "--app",
            "code",
            "-o",
            "out.csv",
        ]);
        let Command::Export(opts) = cli.command else {
            panic!("expected export")
        };
        assert_eq!(opts.format, ExportFormat::Csv);
        assert_eq!(opts.filters.since, "30d");
        assert_eq!(opts.filters.app.as_deref(), Some("code"));
        assert_eq!(
            opts.output.as_deref(),
            Some(std::path::Path::new("out.csv"))
        );
    }
}
