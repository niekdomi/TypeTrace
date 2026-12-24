//! Entry point: wires the CLI to the daemon, reporting and setup commands.

#[cfg(not(target_os = "linux"))]
compile_error!("typetrace reads evdev devices and only supports Linux");

mod aggregate;
mod capture;
mod cli;
mod config;
mod daemon;
mod doctor;
mod filter;
mod html;
mod keymap;
mod layout;
mod model;
mod monitor;
mod paths;
mod pidfile;
mod report;
mod service;
mod store;

use anyhow::Result;
use clap::Parser;
use comfy_table::{Cell, ContentArrangement, Table, presets};
use tracing_subscriber::EnvFilter;

use crate::cli::{Cli, Command, ConfigCommand, ServiceCommand};
use crate::config::Config;
use crate::paths::Paths;

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    init_tracing(cli.verbose);

    match dispatch(&cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Resolves configuration and runs the requested subcommand.
fn dispatch(cli: &Cli) -> Result<std::process::ExitCode> {
    let mut paths = Paths::resolve()?;
    if let Some(path) = &cli.config {
        paths.config_file.clone_from(path);
    }
    let config = Config::load(&paths.config_file)?;

    match &cli.command {
        Command::Daemon => daemon::run(&paths, &config)?,
        Command::Devices => print_devices(&config)?,
        Command::Monitor(args) => monitor::run(&config, args)?,
        Command::Doctor => {
            if !doctor::run(&paths, &config) {
                return Ok(std::process::ExitCode::FAILURE);
            }
        }
        Command::Stats(args) => report::stats(&paths, &config, args)?,
        Command::Export(args) => report::export(&paths, &config, args)?,
        Command::Service(command) => match command {
            ServiceCommand::Install => service::install()?,
            ServiceCommand::Uninstall => service::uninstall()?,
            ServiceCommand::Status => service::status(&paths),
            ServiceCommand::UdevRule => print!("{}", service::UDEV_RULE),
        },
        Command::Config(command) => match command {
            ConfigCommand::Path => println!("{}", paths.config_file.display()),
            ConfigCommand::Init => {
                config.save(&paths.config_file)?;
                println!("Wrote {}", paths.config_file.display());
            }
            ConfigCommand::Show => print!("{}", toml::to_string_pretty(&config)?),
        },
    }
    Ok(std::process::ExitCode::SUCCESS)
}

/// Prints the keyboards the capture backend can see.
fn print_devices(config: &Config) -> Result<()> {
    let devices = capture::discover(&config.capture.devices)?;
    if devices.is_empty() {
        println!("No keyboards found.");
        return Ok(());
    }

    let mut table = Table::new();
    table.load_style(presets::UTF8_HORIZONTAL_ONLY);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    table.set_header(["Device", "Node", "Kind", "Access", "Tracked"]);

    for device in &devices {
        table.add_row(vec![
            Cell::new(&device.name),
            Cell::new(device.node.display()),
            Cell::new(if device.is_virtual {
                "virtual"
            } else {
                "physical"
            }),
            Cell::new(if device.readable {
                "readable"
            } else {
                "denied"
            }),
            Cell::new(if device.selected { "yes" } else { "no" }),
        ]);
    }
    println!("{table}");
    Ok(())
}

/// Configures logging, honouring `RUST_LOG` when present.
fn init_tracing(verbosity: u8) {
    let default = match verbosity {
        0 => "typetrace=info",
        1 => "typetrace=debug",
        _ => "typetrace=trace",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
}
