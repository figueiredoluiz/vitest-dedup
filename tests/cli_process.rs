//! Process-level CLI contracts use Cargo's executable path for integration tests.

#[path = "support/git.rs"]
mod fixture_git;

#[path = "cli_process"]
mod tests {
    use vitest_dedup::cli::ExitCode;
    use vitest_dedup::discovery;
    mod baseline_support;
    mod changed_files_contracts;
    mod command_contracts;
    mod command_support;
    mod diagnostic_paths_contracts;
    mod diagnostic_support;
    mod discovery_contracts;
    mod empty_run_contracts;
    mod file_baseline_contracts;
    mod globals_conflicts;
    mod hook_support;
    mod hooks_contracts;
    mod import_limits_contracts;
    mod memory_contracts;
    mod memory_support;
    mod project_fixtures;
    mod projects_contracts;
    mod record_support;
    mod records_contracts;
    mod refusal_diagnostics_contracts;
    mod revision_baseline_contracts;
    mod rules_contracts;
    mod type_support;
    use baseline_support::*;
    use command_support::*;
    use diagnostic_support::*;
    use hook_support::*;
    use memory_support::*;
    use project_fixtures::*;
    use record_support::*;
    use type_support::*;
}
