use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(name = "owpctl", version, about)]
pub struct Cli {
    /// Keep owpctl's files for this user, or for the whole system.
    #[arg(long, global = true, value_enum, default_value_t = ScopeArg::User)]
    pub scope: ScopeArg,
    /// Keep owpctl's files under this folder instead (in etc/ and var/).
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,
    /// Print results as JSON instead of readable text.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ScopeArg {
    User,
    System,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Install and connect WatchTogether step by step; with --web, on a local page.
    Setup(SetupArgs),
    /// Install the plugin and the session server from the saved setup.
    Install(ApplyArgs),
    /// Change settings, or replace the shared secret with --rotate-jwt-secret.
    Configure(ConfigureArgs),
    /// Check the whole installation and say what fails.
    Doctor(DiagnosticArgs),
    /// Open the local page with the checks and the setup.
    Ui(UiArgs),
    /// Print the same checks as doctor, without writing a support bundle.
    Status(DiagnosticArgs),
    /// Show the session server's logs.
    Logs(LogsArgs),
    /// Update the plugin and the session server to this owpctl's version.
    Upgrade(ApplyArgs),
    /// Copy owpctl's configuration, secret, state and key files to a folder.
    Backup(BackupArgs),
    /// Remove what owpctl installed; Jellyfin and saved rooms stay.
    Uninstall(UninstallArgs),
    /// Manage the public keys the session server accepts.
    Trust(TrustArgs),
    /// Switch to signing with the plugin's own key instead of the shared secret.
    Pair(PairArgs),
    /// List and close active rooms as a Jellyfin administrator.
    Rooms(RoomsArgs),
}

#[derive(Debug, Args)]
pub struct RoomsArgs {
    #[command(subcommand)]
    pub command: RoomsCommand,
}

#[derive(Debug, Subcommand)]
pub enum RoomsCommand {
    /// Show the session server's active rooms.
    List(RoomConnectionArgs),
    /// Close one room after confirmation; its members are told why.
    Close {
        /// ID of the room, as `rooms list` shows it.
        room_id: String,
        /// Skip the interactive confirmation (required with --json or redirected input).
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        connection: RoomConnectionArgs,
    },
}

#[derive(Debug, Args)]
pub struct RoomConnectionArgs {
    /// Override the Jellyfin URL from owpctl configuration.
    #[arg(long)]
    pub jellyfin_url: Option<url::Url>,
    /// Read an authenticated Jellyfin administrator's access token from this file.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Run the setup on a local web page; of the other setup options only --dry-run applies.
    #[arg(long)]
    pub web: bool,
    /// Ask no questions; needs --jellyfin-url or --config.
    #[arg(long)]
    pub non_interactive: bool,
    /// Read the setup from this TOML file instead of asking.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Show what would be set up, without changing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Jellyfin's address, instead of being asked for it.
    #[arg(long)]
    pub jellyfin_url: Option<String>,
}

#[derive(Debug, Args)]
pub struct ApplyArgs {
    /// Show the plan without installing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Confirm the plan; required to install.
    #[arg(long)]
    pub yes: bool,
    /// Install this version instead of this owpctl's.
    #[arg(long)]
    pub version: Option<String>,
    /// File with a Jellyfin administrator API token; required to install.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ConfigureArgs {
    /// Change one setting, as key=value (e.g. session.log-level=debug); repeatable.
    #[arg(long = "set")]
    pub values: Vec<String>,
    /// Replace the shared secret with a new one; needs --yes.
    #[arg(long)]
    pub rotate_jwt_secret: bool,
    /// Show the resulting configuration without changing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// File with a Jellyfin administrator API token; needed once installed.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
    /// Confirm replacing the shared secret.
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct DiagnosticArgs {
    /// Do not print the report.
    #[arg(long)]
    pub quiet: bool,
    /// File with a Jellyfin administrator API token, for the deeper checks.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
    /// With doctor, write a redacted support bundle to this file; status ignores it.
    #[arg(long)]
    pub bundle: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct UiArgs {
    /// Read a Jellyfin administrator API token from this file for deep checks.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
    /// Print the dashboard URL without opening a browser.
    #[arg(long)]
    pub no_open: bool,
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// Number of recent log lines to show before following.
    #[arg(long, default_value_t = 100)]
    pub tail: u32,
    /// Print the recent lines and exit instead of following.
    #[arg(long)]
    pub no_follow: bool,
}

#[derive(Debug, Args)]
pub struct BackupArgs {
    /// Folder for the copies; by default a new one among owpctl's files.
    #[arg(long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct UninstallArgs {
    /// Keep the configuration and the shared secret.
    #[arg(long)]
    pub keep_config: bool,
    /// Confirm the removal; required.
    #[arg(long)]
    pub yes: bool,
    /// File with a Jellyfin administrator API token; required to remove the plugin.
    #[arg(long)]
    pub api_token_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct TrustArgs {
    /// Path of the key list (trust store) file.
    #[arg(long)]
    pub store: PathBuf,
    #[command(subcommand)]
    pub command: TrustCommand,
}

#[derive(Debug, Subcommand)]
pub enum TrustCommand {
    /// Create the key list if it is missing; keys already there are kept.
    Init,
    /// Show the keys and whether each is still accepted.
    List,
    /// Accept a new public key.
    Add {
        /// JSON file with the public key (an RSA JWK).
        #[arg(long)]
        jwk: PathBuf,
        /// Issuer that tokens signed with this key must name.
        #[arg(long)]
        issuer: String,
        /// Audience that tokens signed with this key must name.
        #[arg(long, default_value = "OpenWatchParty")]
        audience: String,
    },
    /// Stop accepting a key.
    Revoke {
        /// ID of the key, as `trust list` shows it.
        #[arg(long)]
        kid: String,
    },
}

#[derive(Debug, Args)]
pub struct PairArgs {
    /// Jellyfin's address.
    #[arg(long)]
    pub jellyfin_url: String,
    /// File with a Jellyfin administrator API token.
    #[arg(long)]
    pub api_token_file: PathBuf,
    /// Key list (trust store) file of this installation.
    #[arg(long)]
    pub trust_store: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn missing_help(command: &clap::Command, path: &str, missing: &mut Vec<String>) {
        for argument in command.get_arguments() {
            let id = argument.get_id().as_str();
            if !matches!(id, "help" | "version") && argument.get_help().is_none() {
                missing.push(format!("{path} <{id}>"));
            }
        }
        for subcommand in command.get_subcommands() {
            let path = format!("{path} {}", subcommand.get_name());
            if subcommand.get_about().is_none() {
                missing.push(path.clone());
            }
            missing_help(subcommand, &path, missing);
        }
    }

    #[test]
    fn every_command_and_argument_has_help() {
        let mut missing = Vec::new();
        missing_help(&Cli::command(), "owpctl", &mut missing);
        assert!(missing.is_empty(), "no help text: {missing:#?}");
    }

    #[test]
    fn logs_defaults_to_a_hundred_lines_and_follows() {
        let cli = Cli::try_parse_from(["owpctl", "logs"]).expect("logs parses");
        let Command::Logs(arguments) = cli.command else {
            panic!("expected the logs command");
        };
        assert_eq!(arguments.tail, 100);
        assert!(!arguments.no_follow);
    }

    #[test]
    fn logs_accepts_tail_and_no_follow() {
        let cli =
            Cli::try_parse_from(["owpctl", "logs", "--tail", "25", "--no-follow"]).expect("parses");
        let Command::Logs(arguments) = cli.command else {
            panic!("expected the logs command");
        };
        assert_eq!(arguments.tail, 25);
        assert!(arguments.no_follow);
    }

    #[test]
    fn doctor_accepts_a_bundle_path() {
        let cli = Cli::try_parse_from(["owpctl", "doctor", "--bundle", "/tmp/owp-bundle.json"])
            .expect("parses");
        let Command::Doctor(arguments) = cli.command else {
            panic!("expected the doctor command");
        };
        assert_eq!(
            arguments.bundle.as_deref(),
            Some(std::path::Path::new("/tmp/owp-bundle.json"))
        );
    }

    #[test]
    fn ui_accepts_a_token_file_and_no_open() {
        let cli = Cli::try_parse_from([
            "owpctl",
            "ui",
            "--api-token-file",
            "/tmp/jellyfin-token",
            "--no-open",
        ])
        .expect("parses");
        let Command::Ui(arguments) = cli.command else {
            panic!("expected the ui command");
        };
        assert_eq!(
            arguments.api_token_file.as_deref(),
            Some(std::path::Path::new("/tmp/jellyfin-token"))
        );
        assert!(arguments.no_open);
    }
}
