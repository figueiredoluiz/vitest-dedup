//! Fixture Git commands must be independent of the caller's repository and configuration.

use std::path::Path;
use std::process::Command;

/// Build a command for one owned fixture, with no inherited Git location/configuration overrides.
pub fn command(root: &Path) -> Command {
    command_with_environment(root, std::env::vars_os())
}

/// Apply the real fixture policy to supplied child environment values without global mutation.
pub fn command_with_environment(
    root: &Path,
    environment: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Command {
    let mut command = Command::new("git");
    for (name, value) in environment {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        } else {
            command.env(name, value);
        }
    }
    command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        );
    command
}
