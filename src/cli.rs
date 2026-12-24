use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::period::Period;

/// Track keyboard shortcut usage in the background.
#[derive(Debug, Parser)]
#[command(name = "typetrace", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the most used shortcuts.
    Stats(StatsArgs),

    /// Create an HTML report with a keyboard heatmap.
    Report(ReportArgs),

    /// Print key events and how they are interpreted, without recording them.
    Monitor(MonitorArgs),

    /// Check the config, layout, daemon and keyboards.
    Doctor,

    /// Record key presses in the foreground.
    Daemon,

    /// Manage the background service and keyboard permissions.
    #[command(subcommand)]
    Service(ServiceCommand),

    /// Show the config file location and the settings in use.
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
}

#[derive(Debug, Args)]
pub struct StatsArgs {
    /// How far back to look, such as `12h` or `30d`, or `all`.
    #[arg(short, long, value_name = "PERIOD", default_value = "7d")]
    pub since: Period,

    /// Maximum number of rows [default: 20 for the table, otherwise no limit]
    #[arg(short = 'n', long, value_name = "ROWS")]
    pub limit: Option<u32>,

    /// Count single keys instead of shortcuts.
    #[arg(long)]
    pub keys: bool,

    /// Output format.
    #[arg(long, value_enum, default_value_t = StatsFormat::Table)]
    pub format: StatsFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum StatsFormat {
    Table,
    Json,
    Csv,
}

#[derive(Debug, Args)]
pub struct ReportArgs {
    /// How far back to look, such as `12h` or `30d`, or `all`.
    #[arg(short, long, value_name = "PERIOD", default_value = "7d")]
    pub since: Period,

    /// File to write; without it the page goes to standard output.
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct MonitorArgs {
    /// Only print shortcuts, hiding everything that is typed.
    #[arg(long)]
    pub shortcuts: bool,
}

#[derive(Debug, Subcommand)]
pub enum ServiceCommand {
    /// Install the systemd user service, then enable and start it.
    Install,

    /// Stop the service and remove it.
    Uninstall,

    /// Print the udev rule that grants read access to keyboards.
    UdevRule,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Write a config file containing the defaults.
    Init {
        /// Replace an existing file.
        #[arg(long)]
        force: bool,
    },
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn stats_shows_a_week_of_shortcuts_by_default() {
        let cli = Cli::parse_from(["typetrace", "stats"]);
        let Command::Stats(arguments) = cli.command else {
            panic!("expected stats")
        };
        assert_eq!(arguments.since.label, "last 7d");
        assert_eq!(arguments.format, StatsFormat::Table);
        assert!(!arguments.keys);
    }

    #[test]
    fn stats_accepts_short_options() {
        let cli = Cli::parse_from(["typetrace", "stats", "-s", "all", "-n", "5"]);
        let Command::Stats(arguments) = cli.command else {
            panic!("expected stats")
        };
        assert_eq!(arguments.since.start_seconds, 0);
        assert_eq!(arguments.limit, Some(5));
    }

    #[test]
    fn config_works_without_a_subcommand() {
        let cli = Cli::parse_from(["typetrace", "config"]);
        assert!(matches!(cli.command, Command::Config { command: None }));
    }
}
