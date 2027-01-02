//! Configuration resolution and filesystem access within the selected source authority.
use super::{resolve, SourceKind, SourceTree, SourceView, Sources};
use oxc_resolver::{FileMetadata, FileSystem, ResolveError, ResolverGeneric};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

impl Sources {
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
    pub(crate) fn emit_options(
        &self,
        from: &Path,
        root: &Path,
    ) -> Option<super::super::EmitOptions> {
        let tree = match &self.0 {
            SourceView::Working(view) => return resolve::emit_options(view, from, root),
            SourceView::Committed(tree) => tree,
        };
        let fs = CommittedFs::of(Arc::clone(tree));
        let resolver = ResolverGeneric::new_with_file_system(fs.clone(), resolve::options());
        let from = tree.canonicalize(from).unwrap_or_else(|_| from.to_owned());
        super::super::nuxt::emit_options(&resolver, &fs, &from, root).ok()
    }
}

/// Builtins and ignored modules are not evidence of missing project-package linkage.
pub(super) fn record_package_absence(error: &ResolveError, tree: &dyn SourceTree) {
    if let ResolveError::NotFound(missing) = error {
        if let Some(name) = package_name(missing) {
            tree.unresolved_package(name);
        }
    }
}

/// The package portion of a recorded bare request, excluding paths, private imports and URLs.
pub(super) fn package_name(specifier: &str) -> Option<&str> {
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
pub(super) fn absent_package_config(error: &ResolveError, tree: &dyn SourceTree) -> bool {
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

/// Request only content within the caller's budget, using catalog metadata when available.
pub(super) fn bounded_committed_bytes(
    tree: &dyn SourceTree,
    path: &Path,
    limit: u64,
) -> Option<Vec<u8>> {
    if tree.file_size(path).is_some_and(|size| size > limit) {
        return None;
    }
    tree.read(path)
        .ok()
        .filter(|bytes| bytes.len() as u64 <= limit)
}

/// Decode source/config text and record invalid committed UTF-8 as an actual failed read.
pub(super) fn text(tree: &Arc<dyn SourceTree>, path: &Path) -> io::Result<String> {
    decode_text(tree.as_ref(), path, tree.read(path)?)
}

/// Decode committed bytes and retain a failed UTF-8 read in the selected catalog.
pub(super) fn decode_text(
    tree: &dyn SourceTree,
    path: &Path,
    bytes: Vec<u8>,
) -> io::Result<String> {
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
pub(super) struct CommittedFs {
    tree: Option<Arc<dyn SourceTree>>,
    read_failed: Arc<AtomicBool>,
}

impl CommittedFs {
    /// Wrap a pinned catalog and record any read failure the resolver's discovery skips.
    pub(super) fn of(tree: Arc<dyn SourceTree>) -> Self {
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
    pub(super) fn read_failed(&self) -> bool {
        self.read_failed.load(Ordering::Relaxed)
    }

    /// Note a failed read other than an absent file, which tsconfig discovery skips.
    fn note(&self, error: &io::Error) {
        if error.kind() != io::ErrorKind::NotFound {
            self.read_failed.store(true, Ordering::Relaxed);
        }
    }
}

impl super::super::nuxt::ManifestText for CommittedFs {}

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
