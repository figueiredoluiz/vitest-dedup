//! Hook scheduling and optional diagnostic records for a completed file.

use super::{lang, Lines, Normalizer, PathBuf, TestCase};
use crate::corpus::hooks::Input;

pub(super) struct HookInput<'a, 'model> {
    pub module: crate::corpus::runners::Module<'model>,
    pub setting: crate::corpus::Setting<'a>,
    pub lines: &'a Lines,
    pub file: &'a crate::corpus::file_facts::Prepared,
    pub tests: &'a [TestCase],
}

pub(in crate::corpus) struct Diagnostics<'a> {
    pub enabled: bool,
    pub sources: &'a lang::Sources,
    pub work: &'a mut crate::behavior::BindingWork,
}

pub(super) struct FileHooks {
    pub helper_sources: Vec<(PathBuf, String)>,
    pub hooks: crate::corpus::Hooks,
    pub diagnostic_hooks: Vec<(PathBuf, crate::corpus::records::DiagnosticHook)>,
}

/// Schedule direct and imported hooks before applying their effects to diagnostic records.
pub(super) fn hooks<'model>(
    input: HookInput<'_, 'model>,
    contributions: crate::corpus::imported::Contributions,
    normalizer: &mut Normalizer<'model>,
    diagnostics: Diagnostics<'_>,
) -> FileHooks {
    use crate::corpus::{hooks, imported};
    let tests = input.tests;
    let imported::Contributions {
        helper_sources,
        hooks: imported_hooks,
        diagnostic_hooks: mut imported_diagnostic_hooks,
        test_sites: imported_tests,
        admitted_calls,
        scheduling_safe,
    } = contributions;
    let hooks = hooks::collect(
        input.analysis(),
        tests,
        normalizer,
        hooks::Expansions {
            hooks: &imported_hooks,
            tests: &imported_tests,
            admitted_calls: &admitted_calls,
            scheduling_safe,
        },
    );
    imported::apply_diagnostic_effects(&mut imported_diagnostic_hooks, &hooks);
    let diagnostic_hooks = input.diagnostic_hooks(&hooks, normalizer, diagnostics);
    let diagnostic_hooks = diagnostic_hooks
        .into_iter()
        .chain(imported_diagnostic_hooks)
        .collect();
    FileHooks {
        helper_sources: helper_sources.into_iter().collect(),
        hooks,
        diagnostic_hooks,
    }
}

impl<'model> HookInput<'_, 'model> {
    /// Use the file's existing inventory and suite structure for hook collection.
    fn analysis(&self) -> Input<'_> {
        Input {
            parsed: self.module.parsed,
            found: &self.file.found,
            structure: &self.file.structure,
            dialect: self.setting.dialect,
            source: self.module.source,
        }
    }

    /// Emit direct hook diagnostics with the source-relative path when available.
    fn diagnostic_hooks(
        &self,
        hooks: &crate::corpus::Hooks,
        normalizer: &mut Normalizer<'model>,
        diagnostics: Diagnostics<'_>,
    ) -> Vec<(PathBuf, crate::corpus::records::DiagnosticHook)> {
        use crate::corpus::records;
        let Self {
            module,
            setting,
            lines,
            file,
            ..
        } = *self;
        let crate::corpus::runners::Module {
            path,
            source,
            parsed,
        } = module;
        let diagnostic_hooks = if diagnostics.enabled {
            records::hooks(
                parsed,
                &file.found,
                hooks,
                normalizer,
                setting.dialect,
                (source, lines),
                diagnostics.work,
            )
        } else {
            Vec::new()
        };
        let diagnostic_path = diagnostics
            .sources
            .relative(path, setting.root)
            .unwrap_or_else(|| {
                path.strip_prefix(setting.root)
                    .unwrap_or(path)
                    .to_path_buf()
            });
        diagnostic_hooks
            .into_iter()
            .map(|hook| (diagnostic_path.clone(), hook))
            .collect()
    }
}
