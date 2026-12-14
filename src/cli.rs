use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "steam-watch",
    version,
    about = "Watch Steam games for deep discounts. Notifies only when a threshold is hit; otherwise just logs."
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    #[command(about = "Interactive terminal UI")]
    Tui,
    #[command(about = "Add a game by store URL or appid")]
    Add {
        #[arg(help = "https://store.steampowered.com/app/2001120/ or 2001120")]
        input: String,
        #[arg(
            long,
            help = "Target price in yuan; hitting it counts even below the discount threshold"
        )]
        target: Option<f64>,
        #[arg(long, help = "Per-game discount threshold percent")]
        min_discount: Option<i32>,
        #[arg(long, help = "Override the auto-fetched name")]
        name: Option<String>,
    },
    #[command(about = "Stop watching a game")]
    Remove {
        appid: u64,
        #[arg(long, help = "Also delete its price history from state")]
        purge: bool,
    },
    #[command(about = "List watched games")]
    List {
        #[arg(long, help = "Also fetch current prices")]
        check: bool,
    },
    #[command(about = "Run one check now")]
    Check {
        #[arg(long, help = "Print verdicts only; do not write state or notify")]
        dry_run: bool,
        #[arg(long, help = "Cross-check the three data sources")]
        verify: bool,
        #[arg(long, help = "Scheduled mode: stay silent unless a threshold is hit")]
        auto: bool,
    },
    #[command(about = "Show price history")]
    History {
        #[arg(help = "Show every watched game when omitted")]
        appid: Option<u64>,
    },
    #[command(about = "Show recent check log lines")]
    Log {
        #[arg(long, default_value_t = 20)]
        tail: usize,
    },
    #[command(about = "Show or change settings")]
    Config {
        #[arg(long, help = "Default discount threshold percent, 0-100")]
        min_discount: Option<i32>,
        #[arg(long, help = "Store region, e.g. CN or US")]
        country: Option<String>,
        #[arg(long, help = "Store language, e.g. english")]
        language: Option<String>,
        #[arg(long, help = "Send desktop notifications, on or off")]
        notify: Option<bool>,
    },
    #[command(about = "Register a daily check")]
    Install {
        #[arg(long, default_value = "21:00", help = "Daily time, HH:MM")]
        at: String,
    },
    #[command(about = "Remove the daily check")]
    Uninstall,
    #[command(about = "Show schedule and paths")]
    Status,
    #[command(about = "Send a test notification")]
    TestNotify,
}
