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

use anyhow::Result;
use clap::Parser;

use crate::cli::{Cli, Command, ConfigCommand, ServiceCommand};
use crate::config::Config;
use crate::paths::Paths;

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    match dispatch(&cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn dispatch(cli: &Cli) -> Result<std::process::ExitCode> {
    let mut paths = Paths::resolve()?;
    if let Some(path) = &cli.config {
        paths.config_file.clone_from(path);
    }
    let load_config = || Config::load(&paths.config_file);

    match &cli.command {
        Command::Daemon => daemon::run(&paths, &load_config()?)?,
        Command::Monitor(args) => monitor::run(&load_config()?, args)?,
        Command::Doctor => {
            if !doctor::run(&paths, load_config()) {
                return Ok(std::process::ExitCode::FAILURE);
            }
        }
        Command::Stats(args) => stats::print_table(&paths, args)?,
        Command::Export(args) => stats::export(&paths, &load_config()?, args)?,
        Command::Service(command) => match command {
            ServiceCommand::Install => service::install()?,
            ServiceCommand::Uninstall => service::uninstall()?,
            ServiceCommand::Status => service::status(&paths),
            ServiceCommand::UdevRule => print!("{}", service::UDEV_RULE),
        },
        Command::Config(command) => match command {
            ConfigCommand::Path => println!("{}", paths.config_file.display()),
            ConfigCommand::Init { force } => {
                Config::write_defaults(&paths.config_file, *force)?;
                println!("Wrote {}", paths.config_file.display());
            }
            ConfigCommand::Show => print!("{}", toml::to_string_pretty(&load_config()?)?),
        },
    }
    Ok(std::process::ExitCode::SUCCESS)
}
