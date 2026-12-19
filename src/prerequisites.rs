//! Names the files and directories a run needed to resolve imports and did not find.
//!
//! The resolver reports why a resolution failed; [`assess`] turns the failures it collected into
//! [`MissingPrerequisite`]s with a path and a fix. It reads the filesystem only to describe the
//! cause (lockfiles, `package.json`, `node_modules`), never to decide that something is missing:
//! a tsconfig is reported only when the resolver itself failed on it, so a project that never
//! needed the file is never told about it.

use crate::lang::{
    take_package_gaps, take_recorded_tsconfig_gaps, ResolutionGaps, TsconfigGap, TsconfigGapDetails,
};
use crate::model::{
    MissingPrerequisite, PrerequisiteKind, TSCONFIG_FILE_SIZE_FIX, TSCONFIG_SELF_REFERENCE_FIX,
    TSCONFIG_TRAVERSAL_FIX, TSCONFIG_UNREADABLE_FIX,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The lockfiles that imply an install command, in priority order.
const LOCKFILES: [(&str, &str); 5] = [
    ("pnpm-lock.yaml", "pnpm install"),
    ("bun.lock", "bun install"),
    ("bun.lockb", "bun install"),
    ("yarn.lock", "yarn install"),
    ("package-lock.json", "npm ci"),
];

const NUXT_CONFIGS: [&str; 5] = [
    "nuxt.config.ts",
    "nuxt.config.js",
    "nuxt.config.mjs",
    "nuxt.config.mts",
    "nuxt.config.cjs",
];

const GENERIC_FIX: &str = "generate or restore this file";
const NO_MANAGER_FIX: &str = "install the dependencies";

/// The prerequisites `gaps` shows to be missing, tsconfig entries first, ordered by path.
///
/// Counts supplied in `gaps` carry broad failure categories, so their repair advice is generic.
/// Use [`assess_recorded`] to report specific causes directly from the working-tree resolver.
#[must_use]
pub fn assess(root: &Path, gaps: &ResolutionGaps) -> Vec<MissingPrerequisite> {
    let configs = gaps.tsconfig.iter().map(|(gap, &unresolved_imports)| {
        (
            gap,
            TsconfigGapDetails {
                unresolved_imports,
                ..TsconfigGapDetails::default()
            },
        )
    });
    assess_gaps(root, configs, &gaps.packages_not_found)
}

/// Drain and report the resolution gaps recorded by the working-tree resolver.
///
/// This replaces draining both gap counters and then calling [`assess`]. It preserves specific
/// causes, such as a project reference to the config itself, that the public count map groups
/// with other unusable configs.
#[must_use]
pub fn assess_recorded(root: &Path) -> Vec<MissingPrerequisite> {
    let configs = take_recorded_tsconfig_gaps();
    let packages = take_package_gaps();
    assess_gaps(
        root,
        configs.iter().map(|(gap, &details)| (gap, details)),
        &packages,
    )
}

/// Assess the recorded paths and counts, using a specific repair when the resolver supplied one.
fn assess_gaps<'a>(
    root: &Path,
    configs: impl Iterator<Item = (&'a TsconfigGap, TsconfigGapDetails)>,
    packages: &BTreeMap<PathBuf, usize>,
) -> Vec<MissingPrerequisite> {
    // The nearest manifest at or above the root governs it, as for Node's own lookup.
    let manifest = governing_manifest(root, |_| true)
        .map(|(_, text)| text)
        .unwrap_or_default();
    let mut missing: Vec<MissingPrerequisite> = configs
        .map(|(gap, details)| {
            let (kind, target) = match gap {
                TsconfigGap::Absent(target) => (PrerequisiteKind::TsconfigExtends, target),
                TsconfigGap::Unreadable(target) => (PrerequisiteKind::TsconfigUnreadable, target),
            };
            let raw = displayed(target, root);
            let path = crate::reporters::terminal_safe(&raw);
            let fix = match kind {
                PrerequisiteKind::TsconfigExtends if !target.is_absolute() => install_fix(root),
                PrerequisiteKind::TsconfigExtends if generated_by_nuxt(&raw, root, &manifest) => {
                    "nuxt prepare".to_string()
                }
                PrerequisiteKind::TsconfigUnreadable => unreadable_config_fix(details).to_owned(),
                _ => GENERIC_FIX.to_string(),
            };
            MissingPrerequisite {
                kind,
                path,
                fix,
                unresolved_imports: details.unresolved_imports,
            }
        })
        .collect();
    missing.sort_by(|a, b| a.path.cmp(&b.path));
    missing.extend(missing_installs(root, packages));
    missing
}

/// Prefer reportable read limits when several lookups named the same config.
fn unreadable_config_fix(details: TsconfigGapDetails) -> &'static str {
    match (
        details.traversal_limited,
        details.file_too_large,
        details.self_reference,
    ) {
        (true, _, _) => TSCONFIG_TRAVERSAL_FIX,
        (false, true, _) => TSCONFIG_FILE_SIZE_FIX,
        (false, false, true) => TSCONFIG_SELF_REFERENCE_FIX,
        (false, false, false) => TSCONFIG_UNREADABLE_FIX,
    }
}

/// One `node_modules` entry per project directory that lists dependencies and had a package import
/// fail in a file with no install on its upward walk, ordered by path.
fn missing_installs(root: &Path, packages: &BTreeMap<PathBuf, usize>) -> Vec<MissingPrerequisite> {
    // A file belongs to the nearest manifest that lists dependencies: a member that lists none
    // relies on what an ancestor installs, as Node's upward `node_modules` lookup does.
    let mut by_project: BTreeMap<&Path, usize> = BTreeMap::new();
    for (directory, count) in packages {
        // Node resolves upward from the importing file, so an install anywhere on that walk,
        // below the manifest included, means the project was installed.
        if has_installed_packages(directory) {
            continue;
        }
        let governing = governing_manifest(directory, lists_dependencies);
        if let Some((governing, _)) = governing {
            *by_project.entry(governing).or_insert(0) += *count;
        }
    }
    let mut entries: Vec<MissingPrerequisite> = by_project
        .into_iter()
        .map(|(project, count)| MissingPrerequisite {
            kind: PrerequisiteKind::NodeModules,
            path: crate::reporters::terminal_safe(&displayed(&project.join("node_modules"), root)),
            fix: install_fix(project),
            unresolved_imports: count,
        })
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

/// Finds usable ancestor metadata without treating a refused manifest as an absent one.
fn governing_manifest(root: &Path, accepts: impl Fn(&str) -> bool) -> Option<(&Path, String)> {
    for directory in root.ancestors() {
        match crate::package_json::read(&directory.join("package.json")) {
            Ok(text) if accepts(&text) => return Some((directory, text)),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    None
}

/// A path as the reports show it, before sanitizing: relative to the root with forward slashes
/// (`..` segments when it lies outside, so no machine-specific prefix is printed). Callers that
/// need the path's real components (the Nuxt check) use this; what is printed goes through
/// `terminal_safe` first, since it is repository-controlled text.
fn displayed(path: &Path, root: &Path) -> String {
    let path = crate::confine::ordinary_path(path);
    let root = crate::confine::ordinary_path(root);
    let relative = if path.is_absolute() {
        let shared = path
            .components()
            .zip(root.components())
            .take_while(|(a, b)| a == b)
            .count();
        if shared == 0 {
            path.to_path_buf()
        } else {
            let ups = root.components().count() - shared;
            let mut out = PathBuf::new();
            (0..ups).for_each(|_| out.push(".."));
            out.extend(path.components().skip(shared));
            out
        }
    } else {
        path.to_path_buf()
    };
    relative.to_string_lossy().replace('\\', "/")
}

/// Whether the missing file sits in `.nuxt` and the project is recognizably a Nuxt one.
fn generated_by_nuxt(path: &str, root: &Path, manifest: &str) -> bool {
    path.split('/').any(|part| part == ".nuxt")
        && (NUXT_CONFIGS.iter().any(|name| root.join(name).is_file())
            || path
                .split("/.nuxt/")
                .next()
                .filter(|prefix| *prefix != path)
                .is_some_and(|prefix| {
                    let project = root.join(prefix);
                    NUXT_CONFIGS.iter().any(|name| project.join(name).is_file())
                        || crate::package_json::read(&project.join("package.json"))
                            .ok()
                            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                            .is_some_and(|value| {
                                dependency_names(&value).any(|name| name == "nuxt")
                            })
                })
            || serde_json::from_str::<serde_json::Value>(manifest)
                .ok()
                .is_some_and(|value| dependency_names(&value).any(|name| name == "nuxt")))
}

/// Names listed under the dependency tables of a parsed `package.json`.
fn dependency_names(manifest: &serde_json::Value) -> impl Iterator<Item = &str> {
    ["dependencies", "devDependencies", "optionalDependencies"]
        .into_iter()
        .filter_map(|field| manifest.get(field)?.as_object())
        .flat_map(|table| table.keys().map(String::as_str))
}

/// Whether `package.json` lists at least one dependency to install.
fn lists_dependencies(manifest: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(manifest)
        .ok()
        .is_some_and(|value| dependency_names(&value).next().is_some())
}

/// Whether `node_modules` holds anything in the root or an ancestor (Node resolves upward).
fn has_installed_packages(root: &Path) -> bool {
    root.ancestors().any(|directory| {
        std::fs::read_dir(directory.join("node_modules"))
            .is_ok_and(|mut entries| entries.next().is_some())
    })
}

/// The install command the nearest lockfile implies, searching the root and its ancestors up to
/// the repository boundary.
fn install_fix(root: &Path) -> String {
    for directory in root.ancestors() {
        if let Some((_, command)) = LOCKFILES
            .iter()
            .find(|(name, _)| directory.join(name).is_file())
        {
            return (*command).to_string();
        }
        if directory.join(".git").exists() {
            break;
        }
    }
    NO_MANAGER_FIX.to_string()
}

#[cfg(test)]
mod traversal_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IncompleteCauses;
    use std::fs;

    /// Builds the tsconfig gaps the resolver would have recorded.
    fn gaps(tsconfig: Vec<(TsconfigGap, usize)>, packages: usize) -> ResolutionGaps {
        assert_eq!(
            packages, 0,
            "package failures need a directory: use gaps_at"
        );
        ResolutionGaps {
            tsconfig: tsconfig.into_iter().collect(),
            packages_not_found: BTreeMap::new(),
        }
    }

    /// `count` failed package imports under `directory`.
    fn gaps_at(directory: &Path, count: usize) -> ResolutionGaps {
        ResolutionGaps {
            tsconfig: BTreeMap::new(),
            packages_not_found: if count == 0 {
                BTreeMap::new()
            } else {
                BTreeMap::from([(directory.to_path_buf(), count)])
            },
        }
    }

    /// Refused local metadata cannot borrow an ancestor's dependency or Nuxt advice.
    #[test]
    fn refused_manifest_stops_advice_at_the_governing_project() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("member");
        fs::create_dir(&root).unwrap();
        fs::write(
            directory.path().join("package.json"),
            r#"{"dependencies":{"nuxt":"1"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("package.json"),
            " ".repeat(crate::package_json::MAX_BYTES as usize + 1),
        )
        .unwrap();
        assert!(assess(&root, &gaps_at(&root, 1)).is_empty());
        let missing = assess(
            &root,
            &gaps(
                vec![(TsconfigGap::Absent(root.join(".nuxt/tsconfig.json")), 1)],
                0,
            ),
        );
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].fix, GENERIC_FIX);
        fs::remove_file(root.join("package.json")).unwrap();
        assert_eq!(assess(&root, &gaps_at(&root, 1)).len(), 1);
        fs::write(
            root.join("package.json"),
            r#"{"dependencies":{"local":"1"}}"#,
        )
        .unwrap();
        assert_eq!(assess(&root, &gaps_at(&root, 1))[0].path, "node_modules");
    }

    /// No recorded failure reports nothing, whatever the project lists.
    #[test]
    fn nothing_recorded_means_nothing_reported() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(
            directory.path().join("package.json"),
            r#"{"dependencies":{"a":"1"}}"#,
        )
        .unwrap();
        assert!(assess(directory.path(), &ResolutionGaps::default()).is_empty());
    }

    /// `bun.lockb` implies `bun install`, and the count passes through.
    #[test]
    fn bun_binary_lockfile_implies_bun() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(root.join("package.json"), r#"{"dependencies":{"a":"1"}}"#).unwrap();
        fs::write(root.join("bun.lockb"), "").unwrap();
        let missing = assess(root, &gaps_at(root, 3));
        assert_eq!(missing[0].fix, "bun install");
        assert_eq!(missing[0].unresolved_imports, 3);
    }

    /// With several lockfiles the priority order decides.
    #[test]
    fn pnpm_wins_over_other_lockfiles() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(root.join("package.json"), r#"{"dependencies":{"a":"1"}}"#).unwrap();
        fs::write(root.join("package-lock.json"), "").unwrap();
        fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(assess(root, &gaps_at(root, 1))[0].fix, "pnpm install");
    }

    /// A lockfile above the repository root is not this project's.
    #[test]
    fn lockfile_search_stops_at_the_repository_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let outer = directory.path();
        fs::write(outer.join("yarn.lock"), "").unwrap();
        let root = outer.join("inner");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("package.json"), r#"{"dependencies":{"a":"1"}}"#).unwrap();
        assert_eq!(assess(&root, &gaps_at(&root, 1))[0].fix, NO_MANAGER_FIX);
    }

    /// `nuxt prepare` needs a `.nuxt` path component and Nuxt evidence in the project.
    #[test]
    fn nuxt_prepare_needs_both_a_nuxt_path_and_nuxt_evidence() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"nuxt":"3"}}"#,
        )
        .unwrap();
        let nuxt = |relative: &str| {
            assess(
                root,
                &gaps(vec![(TsconfigGap::Absent(root.join(relative)), 1)], 0),
            )
            .remove(0)
        };
        assert_eq!(nuxt(".nuxt/tsconfig.json").fix, "nuxt prepare");
        assert_eq!(nuxt("a/.nuxt/tsconfig.app.json").fix, "nuxt prepare");
        assert_eq!(nuxt("base.json").fix, GENERIC_FIX);
        assert_eq!(nuxt("nuxt/tsconfig.json").fix, GENERIC_FIX);
        fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"vue":"3"}}"#,
        )
        .unwrap();
        assert_eq!(nuxt(".nuxt/tsconfig.json").fix, GENERIC_FIX);
    }

    /// A workspace-level scan still names the generation command for its nested Nuxt app.
    #[test]
    fn nested_nuxt_projects_name_their_own_generation_command() {
        for marker in ["nuxt.config.ts", "package.json"] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            let project = root.join("packages/web");
            fs::create_dir_all(&project).unwrap();
            let text = if marker == "package.json" {
                r#"{"dependencies":{"nuxt":"4"}}"#
            } else {
                "export default {}"
            };
            fs::write(project.join(marker), text).unwrap();
            let missing = assess(
                root,
                &gaps(
                    vec![(
                        TsconfigGap::Absent(project.join(".nuxt/tsconfig.app.json")),
                        2,
                    )],
                    0,
                ),
            );
            assert_eq!(missing.len(), 1);
            assert_eq!(missing[0].path, "packages/web/.nuxt/tsconfig.app.json");
            assert_eq!(missing[0].fix, "nuxt prepare");
            assert_eq!(missing[0].unresolved_imports, 2);
        }
    }

    /// A package `extends` target is fixed by installing, not by generating.
    #[test]
    fn package_extends_target_names_the_install_command() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(root.join("yarn.lock"), "").unwrap();
        let missing = assess(
            root,
            &gaps(
                vec![(TsconfigGap::Absent("@scope/tsconfig/base.json".into()), 4)],
                0,
            ),
        );
        assert_eq!(missing[0].path, "@scope/tsconfig/base.json");
        assert_eq!(missing[0].fix, "yarn install");
        assert_eq!(missing[0].kind, PrerequisiteKind::TsconfigExtends);
    }

    /// An unreadable target keeps its kind and control characters are replaced.
    #[test]
    fn unreadable_target_keeps_its_kind_and_a_hostile_path_is_made_printable() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let missing = assess(
            root,
            &gaps(
                vec![(TsconfigGap::Unreadable(root.join("a\u{1b}[2Jb.json")), 1)],
                0,
            ),
        );
        assert_eq!(missing[0].kind, PrerequisiteKind::TsconfigUnreadable);
        assert_eq!(missing[0].path, "a[2Jb.json");
    }

    /// The generator is chosen from the real path, not the sanitized one: a zero-width character
    /// inside `.nuxt` makes it a different directory, which `nuxt prepare` would not create.
    #[test]
    fn a_sanitized_name_does_not_turn_into_a_nuxt_path() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"nuxt":"3"}}"#,
        )
        .unwrap();
        let missing = assess(
            root,
            &gaps(
                vec![(
                    TsconfigGap::Absent(root.join(".nu\u{200b}xt/tsconfig.json")),
                    1,
                )],
                0,
            ),
        );
        assert_eq!(missing[0].path, ".nuxt/tsconfig.json");
        assert_eq!(missing[0].fix, GENERIC_FIX);
    }

    /// A name with bidi, line-separator and zero-width characters reaches no report unchanged.
    #[test]
    fn display_drops_format_and_separator_characters_from_a_path() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let hostile = root.join("x\u{202e}evil\u{2028}y\u{200b}z.json");
        let missing = assess(root, &gaps(vec![(TsconfigGap::Absent(hostile), 1)], 0));
        assert_eq!(missing[0].path, "xevilyz.json");
    }

    /// Missing targets use relative report paths across equivalent Windows disk and UNC prefixes.
    #[cfg(windows)]
    #[test]
    fn windows_prerequisite_paths_share_the_roots_prefix_spelling() {
        for (ordinary, verbatim) in [
            (r"C:\project", r"\\?\C:\project"),
            (r"\\server\share\project", r"\\?\UNC\server\share\project"),
        ] {
            for root in [ordinary, verbatim] {
                for target in [ordinary, verbatim] {
                    assert_eq!(
                        displayed(
                            &Path::new(target).join(".nuxt/tsconfig.json"),
                            Path::new(root)
                        ),
                        ".nuxt/tsconfig.json"
                    );
                    assert_eq!(
                        displayed(
                            &Path::new(target).parent().unwrap().join("shared/base.json"),
                            Path::new(root)
                        ),
                        "../shared/base.json"
                    );
                }
            }
        }
    }

    /// All three conditions are required for a `node_modules` entry.
    #[test]
    fn node_modules_needs_listed_dependencies_a_failed_package_and_no_install() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::write(root.join("package.json"), r#"{"name":"lib"}"#).unwrap();
        assert!(
            assess(root, &gaps_at(root, 5)).is_empty(),
            "no dependencies listed"
        );
        fs::write(root.join("package.json"), r#"{"dependencies":{"a":"1"}}"#).unwrap();
        assert!(
            assess(root, &gaps_at(root, 0)).is_empty(),
            "no package import failed"
        );
        assert_eq!(assess(root, &gaps_at(root, 1)).len(), 1);
        fs::create_dir_all(root.join("node_modules/a")).unwrap();
        assert!(assess(root, &gaps_at(root, 1)).is_empty(), "installed");
    }

    /// A prerequisite makes the run incomplete as a `reads` cause, not a `limits` one.
    #[test]
    fn an_empty_cause_set_is_complete_and_a_prerequisite_is_a_read_failure() {
        let mut causes = IncompleteCauses::default();
        assert!(!causes.any() && causes.reasons().is_empty());
        causes.missing_prerequisites = assess(
            Path::new("/nonexistent-root"),
            &gaps(
                vec![(TsconfigGap::Absent("/nonexistent-root/x.json".into()), 2)],
                0,
            ),
        );
        assert!(causes.any() && causes.failed_reads() && !causes.hit_limits());
        assert_eq!(causes.reasons().len(), 1);
    }

    /// A target outside the root is shown with `..` segments, never an absolute prefix.
    #[test]
    fn a_target_outside_the_root_is_shown_relative() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("app");
        let missing = assess(
            &root,
            &gaps(
                vec![(
                    TsconfigGap::Absent(directory.path().join("shared/base.json")),
                    1,
                )],
                0,
            ),
        );
        assert_eq!(missing[0].path, "../shared/base.json");
    }
}
