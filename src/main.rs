mod cli;
mod commands;
mod config;
mod judge;
mod logfile;
mod notify;
mod schedule;
mod steam;
mod store;
mod tui;

use clap::Parser;
use cli::{Cli, Cmd};

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.cmd {
        Cmd::Tui => tui::run(),
        Cmd::Add {
            input,
            target,
            min_discount,
            name,
        } => commands::cmd_add(&input, target, min_discount, name),
        Cmd::Remove { appid, purge } => commands::cmd_remove(appid, purge),
        Cmd::List { check } => commands::cmd_list(check),
        Cmd::Check {
            dry_run,
            verify,
            auto,
        } => commands::cmd_check(dry_run, verify, auto),
        Cmd::History { appid } => commands::cmd_history(appid),
        Cmd::Log { tail } => commands::cmd_log(tail),
        Cmd::Config {
            min_discount,
            country,
            language,
            notify,
        } => commands::cmd_config(min_discount, country, language, notify),
        Cmd::Install { at } => commands::cmd_install(&at),
        Cmd::Uninstall => commands::cmd_uninstall(),
        Cmd::Status => commands::cmd_status(),
        Cmd::TestNotify => commands::cmd_test_notify(),
    }
}
