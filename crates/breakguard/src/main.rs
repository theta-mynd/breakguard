use breakguard_core::Language;
use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "breakguard",
    version,
    about = "Cross-platform parental screen-time break enforcer"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Install BreakGuard service, NTFS ACLs, and register a managed non-admin user (Admin)
    Install {
        /// Target Windows username (or DOMAIN\user) to manage
        #[arg(long)]
        user: String,
        /// Active screen-time budget in minutes before locking
        #[arg(long, default_value_t = 20)]
        active_minutes: u32,
        /// Mandatory break duration in minutes
        #[arg(long, default_value_t = 10)]
        break_minutes: u32,
        /// Auto-lock countdown in seconds when break overlay is shown
        #[arg(long, default_value_t = 7)]
        overlay_seconds: u32,
        /// Comma-separated pre-lock warning minutes (e.g. 3,1)
        #[arg(long, value_delimiter = ',', default_values_t = [3, 1])]
        warn_minutes: Vec<u32>,
        /// UI language: auto, en, or ja
        #[arg(long, default_value_t = Language::Auto)]
        lang: Language,
        /// Allow managing an account that belongs to local Administrators
        #[arg(long)]
        force_admin: bool,
    },
    /// Stop and remove the BreakGuard service and installed binary (Admin)
    Uninstall {
        /// Also delete C:\ProgramData\breakguard configuration and state
        #[arg(long)]
        purge: bool,
    },
    /// Add another managed user account (Admin)
    AddUser {
        /// Target Windows username to add
        #[arg(long)]
        user: String,
        /// Allow adding an account that belongs to local Administrators
        #[arg(long)]
        force_admin: bool,
    },
    /// Remove a managed user account (Admin)
    RemoveUser {
        /// Username or SID to remove
        #[arg(long)]
        user: String,
    },
    /// Show service status, policy settings, and per-user lock/break times
    Status {
        /// Filter output to a specific username or SID
        #[arg(long)]
        user: Option<String>,
    },
    /// Reset timer state back to Idle (Admin)
    Reset {
        /// Username or SID to reset
        #[arg(long)]
        user: Option<String>,
        /// Reset all managed users
        #[arg(long)]
        all: bool,
    },
    /// Show the fullscreen break overlay (use --preview to test safely without locking)
    Overlay {
        /// Unix epoch timestamp when the break ends
        #[arg(long)]
        until_epoch: i64,
        /// Countdown seconds before auto-locking
        #[arg(long, default_value_t = 7)]
        seconds: u32,
        /// UI language: auto, en, or ja
        #[arg(long, default_value_t = Language::Auto)]
        lang: Language,
        /// Preview mode: allows Esc to close and does not lock the workstation
        #[arg(long)]
        preview: bool,
    },
    /// Internal Windows Service entrypoint
    #[command(hide = true)]
    Service,
    /// Internal user-session tray and notification helper
    #[command(hide = true)]
    Tray {
        #[arg(long)]
        sid: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    #[cfg(windows)]
    let result = match cli.command {
        Commands::Install {
            user,
            active_minutes,
            break_minutes,
            overlay_seconds,
            warn_minutes,
            lang,
            force_admin,
        } => breakguard_win::install::install(breakguard_win::install::InstallOptions {
            user,
            active_minutes,
            break_minutes,
            overlay_seconds,
            warn_minutes,
            language: lang,
            force_admin,
        }),
        Commands::Uninstall { purge } => breakguard_win::install::uninstall(purge),
        Commands::AddUser { user, force_admin } => {
            breakguard_win::install::add_user(&user, force_admin)
        }
        Commands::RemoveUser { user } => breakguard_win::install::remove_user(&user),
        Commands::Status { user } => breakguard_win::install::status(user.as_deref()),
        Commands::Reset { user, all } => breakguard_win::install::reset(user.as_deref(), all),
        Commands::Overlay {
            until_epoch,
            seconds,
            lang,
            preview,
        } => breakguard_win::overlay::run_overlay(until_epoch, seconds, lang, preview),
        Commands::Service => breakguard_win::service::run_service(),
        Commands::Tray { sid } => breakguard_win::tray::run_tray(sid),
    };

    #[cfg(not(windows))]
    let result: Result<(), String> = {
        let _ = cli.command;
        Err("breakguard runtime backend is currently implemented for Windows 11+; macOS support is planned.".to_string())
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
