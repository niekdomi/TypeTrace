#[cfg(not(target_os = "linux"))]
compile_error!("typetrace reads evdev devices and only supports Linux");

mod aggregate;
mod capture;
mod cli;
mod config;
mod daemon;
mod doctor;
mod html;
mod keyboard;
mod keymap;
mod layout;
mod model;
mod monitor;
mod output;
mod paths;
mod period;
mod pidfile;
mod report;
mod service;
mod stats;
mod store;
mod table;

use std::io::IsTerminal;
use std::process::ExitCode;

use anyhow::{Result, bail};
use clap::Parser;

use crate::cli::{Cli, Command, ConfigCommand, ReportArgs, ServiceCommand};
use crate::config::Config;
use crate::paths::Paths;
use crate::store::Store;

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Runs one subcommand.
///
/// # Arguments
/// * `command` - The parsed subcommand with its options.
///
/// # Returns
/// `false` when the command completed but found a problem.
fn run(command: Command) -> Result<bool> {
    let paths = Paths::resolve()?;
    let load_config = || Config::load(&paths.config_file);

    match command {
        Command::Stats(arguments) => stats::run(&paths.database, &arguments)?,
        Command::Report(arguments) => write_report(&paths, &load_config()?, &arguments)?,
        Command::Monitor(arguments) => monitor::run(&load_config()?, &arguments)?,
        Command::Doctor => return Ok(doctor::run(&paths, load_config())),
        Command::Daemon => daemon::run(&paths, &load_config()?)?,
        Command::Service(ServiceCommand::Install) => service::install()?,
        Command::Service(ServiceCommand::Uninstall) => service::uninstall()?,
        Command::Service(ServiceCommand::UdevRule) => print!("{}", service::UDEV_RULE),
        Command::Config { command: None } => print_config(&paths, &load_config()?)?,
        Command::Config {
            command: Some(ConfigCommand::Init { force }),
        } => {
            Config::write_defaults(&paths.config_file, force)?;
            println!("Wrote {}", paths.config_file.display());
        }
    }
    Ok(true)
}

fn write_report(paths: &Paths, config: &Config, arguments: &ReportArgs) -> Result<()> {
    if arguments.output.is_none() && std::io::stdout().is_terminal() {
        bail!("the report is an HTML page; name a file with -o report.html");
    }
    let store = Store::open_readonly(&paths.database)?;
    let page = report::render_page(store.as_ref(), config, &arguments.since)?;
    output::write_text(&page, arguments.output.as_deref())
}

fn print_config(paths: &Paths, config: &Config) -> Result<()> {
    let note = if paths.config_file.exists() {
        ""
    } else {
        " (not created, using defaults)"
    };
    println!("# {}{note}\n", paths.config_file.display());
    print!("{}", toml::to_string_pretty(config)?);
    Ok(())
}
