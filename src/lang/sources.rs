//! Explicit source views for project imports, with no OS fallback from a committed tree.
use super::resolve;
#[cfg(test)]
use oxc_resolver::FileSystem;
use oxc_resolver::{ResolveError, ResolverGeneric};
use resolution::{
    absent_package_config, bounded_committed_bytes, decode_text, record_package_absence, text,
    CommittedFs,
};
use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod resolution;

/// Suffixes tried by Vite's default extensionless resolution.
const VITE_DEFAULT_EXTENSIONS: [&str; 7] = ["mjs", "js", "mts", "ts", "jsx", "tsx", "json"];

/// The importer and its literal request, checked through the selected source authority.
pub(crate) type RelativeImport<'a> = (&'a Path, &'a str);

/// Owned filesystem facts; parser-library types do not cross this boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// Regular file content.
    File,
    /// A directory in the committed tree.
    Directory,
    /// A symbolic link, never followed by a historical view.
    Symlink,
    /// A nonregular entry such as a submodule.
    Other,
}

/// An immutable, bounded source catalog owned by one historical analysis.
pub trait SourceTree: Debug + Send + Sync {
    /// Read committed bytes, enforcing the source-size limit before allocation.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// The recorded size of a regular file, if the catalog can provide it without fetching content.
    fn file_size(&self, _path: &Path) -> Option<u64> {
        None
    }
    /// Classify a path without consulting the host filesystem.
    fn kind(&self, path: &Path) -> Option<SourceKind>;
    /// Normalize an existing virtual path without following a host symlink.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// Record an actual dependency/configuration failure for the caller to refuse.
    fn reject(&self, message: String);
    /// Record absent package configuration without trusting identities formed after the gap.
    fn configuration_gap(&self);
    /// Record an unresolved bare package that may name committed project source.
    fn unresolved_package(&self, name: &str);
    /// Constant-time retained ownership, charged once by the run, not by cache aliases.
    fn retained_bytes(&self) -> usize;
}

/// The source authority shared by every import consumer and its run-scoped caches.
#[derive(Clone, Debug)]
pub struct Sources(SourceView);

#[derive(Clone, Debug)]
enum SourceView {
    /// Clones share an identity for the working resolver's active cache.
    Working(Arc<()>),
    Committed(Arc<dyn SourceTree>),
}

impl Default for Sources {
    fn default() -> Self {
        Self(SourceView::Working(Arc::new(())))
    }
}

impl Sources {
    /// Only a committed view supplies a virtual filesystem catalog.
    fn tree(&self) -> Option<&Arc<dyn SourceTree>> {
        match &self.0 {
            SourceView::Working(_) => None,
            SourceView::Committed(tree) => Some(tree),
        }
    }

    /// Relativize identities through this authority, including equivalent host/root spellings.
    /// A committed catalog never borrows filesystem canonicalization from the working tree.
    pub(crate) fn relative(&self, path: &Path, root: &Path) -> Option<PathBuf> {
        self.canonicalize(path)
            .ok()?
            .strip_prefix(self.canonicalize(root).ok()?)
            .ok()
            .map(Path::to_path_buf)
    }

    /// Canonical path within the selected source authority.
    pub(crate) fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        match self.tree() {
            None => std::fs::canonicalize(path),
            Some(tree) => tree.canonicalize(path),
        }
    }

    /// Pin a committed source tree; a missing virtual path can never become a working file.
    pub fn committed(tree: Arc<dyn SourceTree>) -> Self {
        Self(SourceView::Committed(tree))
    }

    /// Bounded project-source text from the selected view.
    pub(crate) fn read(&self, path: &Path) -> Option<String> {
        match self.tree() {
            None => crate::discovery::read_bounded(path, crate::discovery::MAX_SOURCE_FILE_BYTES)
                .ok()
                .flatten(),
            Some(tree) => text(tree, path).ok(),
        }
    }

    /// Read text within a caller's limit, checking the catalog's size before requesting bytes.
    /// Oversized input is a refusal to inspect, independent of whether it would decode.
    pub(crate) fn read_bounded(&self, path: &Path, limit: u64) -> Option<String> {
        let Some(tree) = self.tree() else {
            return crate::discovery::read_bounded(path, limit).ok().flatten();
        };
        let bytes = bounded_committed_bytes(tree.as_ref(), path, limit)?;
        decode_text(tree.as_ref(), path, bytes).ok()
    }

    /// Probe optional metadata within a byte limit. Undecodable bytes give no proof and leave
    /// the historical source catalog readable.
    pub(crate) fn probe_bounded(&self, path: &Path, limit: u64) -> Option<String> {
        match self.tree() {
            None => crate::discovery::read_bounded(path, limit).ok().flatten(),
            Some(tree) => {
                String::from_utf8(bounded_committed_bytes(tree.as_ref(), path, limit)?).ok()
            }
        }
    }

    /// A project JavaScript/TypeScript import, under the same policy in either view.
    pub(crate) fn resolve(&self, from: &Path, specifier: &str, root: &Path) -> Option<PathBuf> {
        let file = self.resolve_file(from, specifier, root)?;
        file.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| resolve::EXTENSIONS.contains(&extension))
            .then_some(file)
    }

    /// Whether a literal relative source unambiguously names the already resolved project file.
    pub(crate) fn unique_relative_source(
        &self,
        request: RelativeImport<'_>,
        resolved: &Path,
        root: &Path,
    ) -> bool {
        let (from, specifier) = request;
        #[cfg(test)]
        crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.set(count.get() + 1));
        if !plain_relative_request(specifier) {
            return false;
        }
        let Some(specifier) = super::text::to_utf8(specifier) else {
            return false;
        };
        let Some(directory) = from.parent() else {
            return false;
        };
        let path = directory.join(specifier.as_ref());
        if path
            .parent()
            .is_none_or(|parent| self.relative(parent, root).is_none())
        {
            return false;
        }
        let Some(file) = self.relative_file(path, resolved) else {
            return false;
        };
        matches!(self.entry_kind(&file), Ok(Some(SourceKind::File)))
            && self
                .relative(&file, root)
                .is_some_and(|file| self.relative(resolved, root) == Some(file))
    }

    /// Select a literal path or its sole Vite-default suffix after parent confinement.
    fn relative_file(&self, path: PathBuf, resolved: &Path) -> Option<PathBuf> {
        if path.extension().is_some() {
            return Some(path);
        }
        let extension = resolved
            .extension()
            .and_then(|extension| extension.to_str())?;
        if !VITE_DEFAULT_EXTENSIONS.contains(&extension)
            || !self.entry_absent(&path)
            || VITE_DEFAULT_EXTENSIONS
                .into_iter()
                .any(|other| other != extension && !self.entry_absent(&path.with_extension(other)))
        {
            return None;
        }
        Some(path.with_extension(extension))
    }

    /// Classify an entry within the current source view, retaining metadata errors.
    fn entry_kind(&self, path: &Path) -> io::Result<Option<SourceKind>> {
        if let Some(tree) = self.tree() {
            return Ok(tree.kind(path));
        }
        match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                let kind = metadata.file_type();
                Ok(Some(if kind.is_file() {
                    SourceKind::File
                } else if kind.is_dir() {
                    SourceKind::Directory
                } else if kind.is_symlink() {
                    SourceKind::Symlink
                } else {
                    SourceKind::Other
                }))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether the current source view establishes that the path has no directory entry.
    pub(crate) fn entry_absent(&self, path: &Path) -> bool {
        matches!(self.entry_kind(path), Ok(None))
    }

    /// Whether the current source view establishes that the path is a regular file and not a
    /// symbolic link. A read right after it follows no link out of the tree and waits on no pipe;
    /// the read does not repeat the check, so an entry replaced in between is read as whatever
    /// it then is.
    pub(crate) fn entry_is_regular_file(&self, path: &Path) -> bool {
        matches!(self.entry_kind(path), Ok(Some(SourceKind::File)))
    }

    /// Check package location and report the manifest of a confined working-tree link for the
    /// caller to inspect. Absent packages and regular installations require no link manifest.
    /// A committed link cannot supply location evidence.
    pub(crate) fn linked_package_manifest(
        &self,
        root: &Path,
        modules: &Path,
        name: &str,
    ) -> Result<Option<PathBuf>, ()> {
        match self.entry_kind(modules) {
            Ok(None) => return Ok(None),
            Ok(Some(SourceKind::Directory)) => {}
            _ => return Err(()),
        }
        let package = modules.join(name);
        let (package, linked) = match self.entry_kind(&package) {
            Ok(None) => return Ok(None),
            Ok(Some(SourceKind::Directory)) => Some((package, false)),
            Ok(Some(SourceKind::Symlink)) if self.tree().is_none() => self
                .canonicalize(modules)
                .ok()
                .zip(self.canonicalize(&package).ok())
                .and_then(|(modules, target)| {
                    in_ancestor_dependency_store(root, modules.parent()?, &target)
                        .then_some((target, true))
                }),
            _ => None,
        }
        .ok_or(())?;
        let manifest = package.join("package.json");
        if !self.entry_is_regular_file(&manifest) {
            return Err(());
        }
        Ok(linked.then_some(manifest))
    }

    /// How a static import names its module in a key: the file it resolves to, root-relative so
    /// one tree keys alike wherever it lies, or its spelling when it resolves to none, each tagged
    /// so a project path never reads as a package spelling. A traversal refusal cannot prove
    /// identity across source files. Vite query and fragment suffixes stay part of the key.
    pub(crate) fn module_key(&self, from: &Path, specifier: &str, root: &Path) -> String {
        let refused_before = resolve::traversal_refusals();
        let Some(file) = self.resolve_file(from, specifier, root) else {
            if resolve::traversal_refusals() != refused_before {
                let importer = self.relative(from, root).unwrap_or_else(|| from.to_owned());
                return format!("unverified-import:{importer:?}:{specifier:?}");
            }
            return format!("spelled:{specifier}");
        };
        let module = self.relative(&file, root).unwrap_or(file);
        format!("file:{}{}", module.display(), query(specifier))
    }

    /// Resolve any project file, isolating every resolver metadata/configuration read as well.
    pub(crate) fn resolve_file(
        &self,
        from: &Path,
        specifier: &str,
        root: &Path,
    ) -> Option<PathBuf> {
        let specifier = super::text::to_utf8(specifier)?;
        let specifier = specifier.as_ref();
        let tree = match &self.0 {
            SourceView::Working(view) => {
                return resolve::resolve_file_in_view(Some(view), from, specifier, root);
            }
            SourceView::Committed(tree) => tree,
        };
        // This resolver lasts one lookup; its opaque caches are never retained by the engine.
        let fs = CommittedFs::of(Arc::clone(tree));
        let resolver = ResolverGeneric::new_with_file_system(fs.clone(), resolve::options());
        // A verbatim Windows prefix contains `?`, which the resolver parses as a query.
        // Use the catalog's identity; supplied caller text may have no catalog entry.
        let from = tree.canonicalize(from).unwrap_or_else(|_| from.to_owned());
        let file = match super::nuxt::resolve_file(&resolver, &fs, (&from, specifier), root) {
            Ok(file) => file.into_path_buf(),
            Err(
                error @ (ResolveError::NotFound(_)
                | ResolveError::Builtin { .. }
                | ResolveError::Ignored(_)),
            ) => {
                record_package_absence(&error, tree.as_ref());
                return None;
            }
            Err(error) if absent_package_config(&error, tree.as_ref()) => {
                tree.configuration_gap();
                return None;
            }
            Err(error) => {
                tree.reject(format!(
                    "historical resolution from {} for {specifier:?} failed: {error}",
                    from.display()
                ));
                return None;
            }
        };
        resolve::project_file(file, root, |path| tree.canonicalize(path))
    }
}

/// An unadorned relative spelling, checked before decoding or filesystem metadata.
fn plain_relative_request(specifier: &str) -> bool {
    (specifier.starts_with("./") || specifier.starts_with("../"))
        && !specifier.ends_with('/')
        && !specifier.contains('\\')
        && query(specifier).is_empty()
}

/// Whether the canonical target lies below an ancestor's `node_modules` within the analysis root.
fn in_ancestor_dependency_store(root: &Path, owner: &Path, target: &Path) -> bool {
    let (Ok(owner), Ok(target)) = (owner.strip_prefix(root), target.strip_prefix(root)) else {
        return false;
    };
    let mut ancestors = owner.components();
    let mut target = target.components();
    target
        .find(|part| part.as_os_str() == "node_modules" || ancestors.next() != Some(*part))
        .is_some_and(|part| part.as_os_str() == "node_modules" && target.next().is_some())
}

/// The `?query` or `#fragment` ending `specifier`, which the resolver drops and Vite loads as a
/// different module; empty when there is none. A leading `#` is a package import, not a fragment.
pub(crate) fn query(specifier: &str) -> &str {
    specifier
        .char_indices()
        .find(|&(at, c)| c == '?' || (c == '#' && at > 0))
        .map_or("", |(at, _)| &specifier[at..])
}

impl crate::memory::HeapBytes for Sources {
    /// Runs charge the shared catalog once; inventory/export cache aliases do not charge it.
    fn heap_bytes(&self) -> usize {
        self.tree().map_or(0, |tree| tree.retained_bytes())
    }
}

#[cfg(test)]
mod tests;
