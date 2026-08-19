//! Mapping from parsed CLI arguments to an initial process title.
//!
//! This logic depends on the clap `Args`/`Command` types defined in `cli`, so
//! it lives in the CLI layer. The low-level title-setting primitives it uses
//! (`compact_process_title`, `session_name`, `set_title`) live in the
//! `process_title` core module.

use crate::cli::args::{AmbientCommand, Args, Command};
use crate::process_title::{compact_process_title, session_name, set_title};

pub(crate) fn initial_title(args: &Args) -> String {
    match &args.command {
        Some(Command::Serve { .. }) => "fusion_code:server".to_string(),
        Some(Command::Acp) => "fusion_code acp".to_string(),
        Some(Command::Server { .. }) => "fusion_code server".to_string(),
        Some(Command::Connect) => "fusion_code:client".to_string(),
        #[cfg(unix)]
        Some(Command::ApiBridge { .. }) => "fusion_code api-bridge".to_string(),
        Some(Command::Run { .. }) => "fusion_code run".to_string(),
        Some(Command::Login { .. }) => "fusion_code login".to_string(),
        Some(Command::Account { .. }) => "fusion_code account".to_string(),
        Some(Command::Repl) => "fusion_code repl".to_string(),
        Some(Command::Update) => "fusion_code update".to_string(),
        Some(Command::Version { .. }) => "fusion_code version".to_string(),
        Some(Command::Usage { .. }) => "fusion_code usage".to_string(),
        Some(Command::Telemetry(_)) => "fusion_code telemetry".to_string(),
        Some(Command::SelfDev { .. }) => "fusion_code:selfdev".to_string(),
        Some(Command::Debug { .. }) => "fusion_code debug".to_string(),
        Some(Command::Auth(_)) => "fusion_code auth".to_string(),
        Some(Command::Provider(_)) => "fusion_code provider".to_string(),
        Some(Command::Memory(_)) => "fusion_code memory".to_string(),
        Some(Command::Session(_)) => "fusion_code session".to_string(),
        Some(Command::Ambient(subcommand)) => match subcommand {
            AmbientCommand::RunVisible => "fusion_code ambient visible".to_string(),
            _ => "fusion_code ambient".to_string(),
        },
        Some(Command::Cloud(_)) => "fusion_code cloud".to_string(),
        Some(Command::Pair { .. }) => "fusion_code pair".to_string(),
        Some(Command::Permissions) => "fusion_code permissions".to_string(),
        Some(Command::Transcript { .. }) => "fusion_code transcript".to_string(),
        Some(Command::Dictate { .. }) => "fusion_code dictate".to_string(),
        Some(Command::SetupHotkey {
            listen_macos_hotkey,
            notify_cli_launch,
            listen_windows_hotkey,
            uninstall,
        }) => {
            if *listen_macos_hotkey || *listen_windows_hotkey {
                "fusion_code hotkey listener".to_string()
            } else if notify_cli_launch.is_some() {
                "fusion_code shortcut reminder".to_string()
            } else if *uninstall {
                "fusion_code hotkey uninstall".to_string()
            } else {
                "fusion_code hotkey setup".to_string()
            }
        }
        Some(Command::Browser { .. }) => "fusion_code browser".to_string(),
        Some(Command::Replay { .. }) => "fusion_code replay".to_string(),
        Some(Command::Model(_)) => "fusion_code model".to_string(),
        Some(Command::ProviderTestCoverage { .. }) => "fusion_code provider-test-coverage".to_string(),
        Some(Command::ProviderDoctor { .. }) => "fusion_code provider-doctor".to_string(),
        Some(Command::AuthTest { .. }) => "fusion_code auth-test".to_string(),
        Some(Command::Restart { .. }) => "fusion_code restart".to_string(),
        Some(Command::Menubar { .. }) => "fusion_code menubar".to_string(),
        Some(Command::SetupLauncher) => "fusion_code setup-launcher".to_string(),
        None => {
            if let Some(resume) = args.resume.as_deref().filter(|resume| !resume.is_empty()) {
                let prefix = if crate::cli::selfdev::client_selfdev_requested() {
                    "fusion_code:d:"
                } else {
                    "fusion_code:c:"
                };
                compact_process_title(prefix, Some(&session_name(resume)))
            } else if crate::cli::selfdev::client_selfdev_requested() {
                "fusion_code:selfdev".to_string()
            } else {
                "fusion_code:client".to_string()
            }
        }
    }
}

pub(crate) fn set_initial_title(args: &Args) {
    set_title(initial_title(args));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::lock_test_env;
    use clap::Parser;

    const SELFDEV_ENV: &str = fusion_code_selfdev_types::CLIENT_SELFDEV_ENV;

    fn with_selfdev_env_removed<T>(f: impl FnOnce() -> T) -> T {
        let _guard = lock_test_env();
        let previous = std::env::var_os(SELFDEV_ENV);
        crate::env::remove_var(SELFDEV_ENV);
        let result = f();
        if let Some(value) = previous {
            crate::env::set_var(SELFDEV_ENV, value);
        }
        result
    }

    #[test]
    fn initial_title_labels_server() {
        with_selfdev_env_removed(|| {
            let args = Args::parse_from(["fusion_code", "serve"]);
            assert_eq!(initial_title(&args), "fusion_code:server");
        });
    }

    #[test]
    fn initial_title_labels_resume_client_with_short_name() {
        with_selfdev_env_removed(|| {
            let args = Args::parse_from(["fusion_code", "--resume", "session_fox_123"]);
            assert_eq!(initial_title(&args), "fusion_code:c:fox");
        });
    }

    #[test]
    fn initial_title_labels_selfdev_command() {
        with_selfdev_env_removed(|| {
            let args = Args::parse_from(["fusion_code", "self-dev"]);
            assert_eq!(initial_title(&args), "fusion_code:selfdev");
        });
    }

    #[test]
    fn initial_title_labels_windows_hotkey_listener() {
        let args = Args::parse_from(["fusion_code", "setup-hotkey", "--listen-windows-hotkey"]);
        assert_eq!(initial_title(&args), "fusion_code hotkey listener");
    }

    #[test]
    fn initial_title_labels_hotkey_uninstall() {
        let args = Args::parse_from(["fusion_code", "setup-hotkey", "--uninstall"]);
        assert_eq!(initial_title(&args), "fusion_code hotkey uninstall");
    }
}
