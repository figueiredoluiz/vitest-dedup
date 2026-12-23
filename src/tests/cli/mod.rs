//! Shared setup and modules for the binary CLI contracts.
use super::*;
use vitest_dedup::cli::FailOnIncomplete;
use vitest_dedup::config::ConfigOverrides;
use vitest_dedup::model::IncompleteCauses;
mod bookkeeping;
mod color;
mod incomplete_modes;
mod paths;
mod quality_exits;

/// Load a temporary fixture config with the requested threshold override.
pub(super) fn config_with_threshold(threshold: u8) -> Config {
    let directory = tempfile::tempdir().unwrap();
    Config::load(
        directory.path(),
        ConfigOverrides {
            threshold: Some(threshold),
            ..ConfigOverrides::default()
        },
    )
    .unwrap()
}
