//! Explicit source views for project imports, with no OS fallback from a committed tree.
use super::resolve;
use oxc_resolver::{FileMetadata, FileSystem, ResolveError, ResolverGeneric};
use std::fmt::Debug;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Suffixes tried by Vite's default extensionless resolution.
const VITE_DEFAULT_EXTENSIONS: [&str; 7] = ["mjs", "js", "mts", "ts", "jsx", "tsx", "json"];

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
        from: &Path,
        specifier: &str,
        resolved: &Path,
        root: &Path,
    ) -> bool {
        #[cfg(test)]
        crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.set(count.get() + 1));
        if !(specifier.starts_with("./") || specifier.starts_with("../"))
            || specifier.ends_with('/')
            || specifier.contains('\\')
            || !query(specifier).is_empty()
        {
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
        let file = if path.extension().is_some() {
            path
        } else {
            let Some(extension) = resolved
                .extension()
                .and_then(|extension| extension.to_str())
            else {
                return false;
            };
            if !VITE_DEFAULT_EXTENSIONS.contains(&extension)
                || !self.entry_absent(&path)
                || VITE_DEFAULT_EXTENSIONS.into_iter().any(|other| {
                    other != extension && !self.entry_absent(&path.with_extension(other))
                })
            {
                return false;
            }
            path.with_extension(extension)
        };
        matches!(self.entry_kind(&file), Ok(Some(SourceKind::File)))
            && self
                .relative(&file, root)
                .is_some_and(|file| self.relative(resolved, root) == Some(file))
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

    /// Whether the configuration a default script transform reads for `from` resolves. Each
    /// ancestor `tsconfig.json` must be a regular file, since a transform reads it and fails
    /// otherwise. The working tree then requires every one to resolve. A committed view follows
    /// the resolver's own discovery, which loads each ancestor up to the config that owns the
    /// file, as the transform does: a config the transform never reads can no longer reject the
    /// catalog, and a failure withholds this proof and keeps the historical error rules. A
    /// config that discovery skips because it cannot be read fails here, since a transform reads
    /// it instead.
    pub(crate) fn transform_config_known(&self, from: &Path) -> bool {
        #[cfg(test)]
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.set(count.get() + 1));
        if !matches!(
            from.extension().and_then(|extension| extension.to_str()),
            Some("ts" | "mts" | "tsx" | "jsx")
        ) {
            return true;
        }
        let Some(directory) = from
            .parent()
            .and_then(|parent| self.canonicalize(parent).ok())
        else {
            return false;
        };
        let mut present = Vec::new();
        for directory in directory.ancestors() {
            let config = directory.join("tsconfig.json");
            match self.entry_kind(&config) {
                Ok(None) => {}
                Ok(Some(SourceKind::File)) => present.push(config),
                _ => return false,
            }
        }
        let tree = match &self.0 {
            SourceView::Working(view) => {
                return present.iter().all(|config| {
                    resolve::validate_tsconfig(view, crate::confine::ordinary_path(config).as_ref())
                });
            }
            SourceView::Committed(tree) => tree,
        };
        // Discovery reads an absolute path; the module keeps its catalog identity.
        let module = directory.join(from.file_name().unwrap_or_default());
        // This resolver lasts one lookup; its opaque caches are never retained by the engine.
        let fs = CommittedFs::of(Arc::clone(tree));
        let resolver = ResolverGeneric::new_with_file_system(fs.clone(), resolve::options());
        match resolver.find_tsconfig(&module) {
            Ok(_) => !fs.read_failed(),
            Err(error) => {
                if absent_package_config(&error, tree.as_ref()) {
                    tree.configuration_gap();
                } else {
                    tree.reject(format!(
                        "historical transform configuration for {} failed: {error}",
                        module.display()
                    ));
                }
                false
            }
        }
    }

    /// Import emission settings for this source view, absent when configuration could not be read.
    pub(crate) fn emit_options(&self, from: &Path, root: &Path) -> Option<super::EmitOptions> {
        let tree = match &self.0 {
            SourceView::Working(view) => return resolve::emit_options(view, from, root),
            SourceView::Committed(tree) => tree,
        };
        let fs = CommittedFs::of(Arc::clone(tree));
        let resolver = ResolverGeneric::new_with_file_system(fs.clone(), resolve::options());
        let from = tree.canonicalize(from).unwrap_or_else(|_| from.to_owned());
        super::nuxt::emit_options(&resolver, &fs, &from, root).ok()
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

/// Builtins and ignored modules are not evidence of missing project-package linkage.
fn record_package_absence(error: &ResolveError, tree: &dyn SourceTree) {
    if let ResolveError::NotFound(missing) = error {
        if let Some(name) = package_name(missing) {
            tree.unresolved_package(name);
        }
    }
}

/// The package portion of a recorded bare request, excluding paths, private imports and URLs.
fn package_name(specifier: &str) -> Option<&str> {
    if specifier.starts_with(['.', '/', '#']) {
        return None;
    }
    let path = specifier.split(['?', '#']).next()?;
    if path.contains(['\\', ':']) {
        return None;
    }
    let mut parts = path.split('/');
    let first = parts.next().filter(|part| !part.is_empty())?;
    if first.starts_with('@') {
        let second = parts.next().filter(|part| !part.is_empty())?;
        Some(&path[..first.len() + 1 + second.len()])
    } else {
        Some(first)
    }
}

/// Only typed absence of package configuration may degrade the pass instead of refusing it.
fn absent_package_config(error: &ResolveError, tree: &dyn SourceTree) -> bool {
    match error {
        ResolveError::TsconfigNotFound(path) => {
            let bare = path.to_str().is_some_and(|text| {
                !text.is_empty()
                    && !text.starts_with(['.', '#'])
                    && !text.contains(['\\', ':'])
                    && path
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)))
            });
            bare || absent_committed_package_path(path, tree)
        }
        ResolveError::TsconfigLoadFailed { path, source } => {
            absent_package_config(source, tree)
                || matches!(source.as_ref(), ResolveError::IOError(error)
                    if io::Error::from(error.clone()).kind() == io::ErrorKind::NotFound
                        && absent_committed_package_path(path, tree))
        }
        _ => false,
    }
}

/// An absolute package path must be absent inside the virtual namespace, never on the host.
fn absent_committed_package_path(path: &Path, tree: &dyn SourceTree) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && path.ancestors().any(|ancestor| {
            ancestor
                .file_name()
                .is_some_and(|name| name == "node_modules")
                && ancestor
                    .parent()
                    .is_some_and(|parent| tree.kind(parent) == Some(SourceKind::Directory))
        })
        && match tree.kind(path) {
            None => true,
            Some(SourceKind::Directory) => tree.kind(&path.join("tsconfig.json")).is_none(),
            Some(_) => false,
        }
}

impl crate::memory::HeapBytes for Sources {
    /// Runs charge the shared catalog once; inventory/export cache aliases do not charge it.
    fn heap_bytes(&self) -> usize {
        self.tree().map_or(0, |tree| tree.retained_bytes())
    }
}

/// Request only content within the caller's budget, using catalog metadata when available.
fn bounded_committed_bytes(tree: &dyn SourceTree, path: &Path, limit: u64) -> Option<Vec<u8>> {
    if tree.file_size(path).is_some_and(|size| size > limit) {
        return None;
    }
    tree.read(path)
        .ok()
        .filter(|bytes| bytes.len() as u64 <= limit)
}

/// Decode source/config text and record invalid committed UTF-8 as an actual failed read.
fn text(tree: &Arc<dyn SourceTree>, path: &Path) -> io::Result<String> {
    decode_text(tree.as_ref(), path, tree.read(path)?)
}

/// Decode committed bytes and retain a failed UTF-8 read in the selected catalog.
fn decode_text(tree: &dyn SourceTree, path: &Path, bytes: Vec<u8>) -> io::Result<String> {
    String::from_utf8(bytes).map_err(|_| {
        let message = format!(
            "historical dependency {} is not valid UTF-8",
            path.display()
        );
        tree.reject(message.clone());
        io::Error::new(io::ErrorKind::InvalidData, message)
    })
}

/// The default required by the resolver trait is an empty filesystem, never OS access.
#[derive(Clone, Default)]
struct CommittedFs {
    tree: Option<Arc<dyn SourceTree>>,
    read_failed: Arc<AtomicBool>,
}

impl CommittedFs {
    /// Wrap a pinned catalog and record any read failure the resolver's discovery skips.
    fn of(tree: Arc<dyn SourceTree>) -> Self {
        Self {
            tree: Some(tree),
            read_failed: Arc::default(),
        }
    }

    /// An uninitialized adapter fails closed even if a future resolver calls its factory.
    fn tree(&self) -> io::Result<&Arc<dyn SourceTree>> {
        self.tree
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no committed source view"))
    }

    /// Whether a committed read or metadata check failed during this resolver's lookups.
    fn read_failed(&self) -> bool {
        self.read_failed.load(Ordering::Relaxed)
    }

    /// Note a failed read other than an absent file, which tsconfig discovery skips.
    fn note(&self, error: &io::Error) {
        if error.kind() != io::ErrorKind::NotFound {
            self.read_failed.store(true, Ordering::Relaxed);
        }
    }
}

impl super::nuxt::ManifestText for CommittedFs {}

impl FileSystem for CommittedFs {
    /// A factory cannot manufacture access to the working tree.
    fn new() -> Self {
        Self::default()
    }

    /// All content is supplied by the pinned catalog.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.tree()?
            .read(path)
            .inspect_err(|error| self.note(error))
    }

    /// Resolver configuration uses the same bounded committed bytes as source files.
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        text(self.tree()?, path).inspect_err(|error| self.note(error))
    }

    /// Symbolic links and other nonregular entries are refused instead of traversed.
    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let tree = self.tree()?;
        match tree.kind(path) {
            Some(SourceKind::File) => Ok(FileMetadata::new(true, false, false)),
            Some(SourceKind::Directory) => Ok(FileMetadata::new(false, true, false)),
            Some(SourceKind::Symlink | SourceKind::Other) => {
                let message = format!(
                    "historical dependency {} is not a regular file or directory",
                    path.display()
                );
                self.read_failed.store(true, Ordering::Relaxed);
                tree.reject(message.clone());
                Err(io::Error::new(io::ErrorKind::Unsupported, message))
            }
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Historical links are never followed, so lstat and stat share the refusal policy.
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.metadata(path)
    }

    /// No link target is ever read from either the host or committed link content.
    fn read_link(&self, _path: &Path) -> Result<PathBuf, ResolveError> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "historical symbolic links are not followed",
        )
        .into())
    }

    /// Canonicalization stays within the virtual namespace.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.tree()?.canonicalize(path)
    }
}

#[cfg(test)]
mod tests;
