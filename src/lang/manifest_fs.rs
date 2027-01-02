//! Bounded metadata reads for working-tree module resolution.

use super::nuxt::ManifestText;
use oxc_resolver::{
    FileMetadata, FileSystem, FileSystemOs, Resolution, ResolveError, ResolveOptions,
    ResolverGeneric,
};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Configuration budget refusal or the native error from a working-tree lookup.
#[derive(Debug)]
pub(super) enum LookupError {
    Resolver(ResolveError),
    ConfigLimit(PathBuf),
}

/// A refused metadata read recorded independently of the selected resolver error.
pub(super) enum ReadRefusal<'a> {
    Manifest,
    Config { path: &'a Path, file_limited: bool },
}

/// Cache identity for resolving imports or emission options, or validating an explicit config.
struct LookupScope {
    path: PathBuf,
    root: Option<PathBuf>,
}

/// Resolver with one active lookup scope and its shared filesystem.
pub(super) struct ManifestResolver {
    resolver: ResolverGeneric<ManifestFileSystem>,
    fs: ManifestFileSystem,
    view: Option<Arc<()>>,
    scope: Option<LookupScope>,
    on_refusal: fn(ReadRefusal<'_>),
}

impl ManifestResolver {
    /// Keep Oxc's configuration policy and bound the metadata reads it requests.
    pub(super) fn new(options: ResolveOptions, on_refusal: fn(ReadRefusal<'_>)) -> Self {
        let fs = ManifestFileSystem::new();
        Self {
            resolver: ResolverGeneric::new_with_file_system(fs.clone(), options),
            fs,
            view: None,
            scope: None,
            on_refusal,
        }
    }

    /// Retain only the active source view's cache, even when the next view uses the same path.
    pub(super) fn select_view(&mut self, view: Option<&Arc<()>>) {
        let same_view = match (&self.view, view) {
            (None, None) => true,
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            _ => false,
        };
        if !same_view {
            self.resolver.clear_cache();
            self.scope = None;
            self.view = view.cloned();
        }
    }

    /// Resolve an import in the configuration scope of its importer and analysis root.
    pub(super) fn resolve_file(
        &mut self,
        file: &Path,
        specifier: &str,
        root: &Path,
    ) -> Result<Resolution, LookupError> {
        self.lookup((file, Some(root)), |this| {
            super::nuxt::resolve_file(&this.resolver, &this.fs, (file, specifier), root)
        })
    }

    /// Read the same TypeScript configuration as a project import resolution.
    pub(super) fn emit_options(
        &mut self,
        file: &Path,
        root: &Path,
    ) -> Result<super::EmitOptions, LookupError> {
        self.lookup((file, Some(root)), |this| {
            super::nuxt::emit_options(&this.resolver, &this.fs, file, root)
        })
    }

    /// Resolve a known transform config, without automatic discovery skipping its read error.
    pub(super) fn validate_tsconfig(&mut self, path: &Path) -> Result<(), LookupError> {
        self.lookup((path, None), |this| {
            this.fs
                .discover(|| this.resolver.resolve_tsconfig(path))
                .map(|_| ())
        })
    }

    /// Reuse native cache entries only for a repeat of the same lookup identity.
    fn lookup<T>(
        &mut self,
        (path, root): (&Path, Option<&Path>),
        read: impl FnOnce(&Self) -> Result<T, ResolveError>,
    ) -> Result<T, LookupError> {
        let new_scope = || LookupScope {
            path: path.to_owned(),
            root: root.map(Path::to_owned),
        };
        let scope = self.scope.get_or_insert_with(new_scope);
        if scope.path != path || scope.root.as_deref() != root {
            self.resolver.clear_cache();
            *scope = new_scope();
        }
        let result = read(self);
        let reads = std::mem::take(&mut *self.fs.metadata_reads());
        if reads.manifest_refusal.is_some() {
            (self.on_refusal)(ReadRefusal::Manifest);
        }
        let refusal = match (reads.config_refusal, reads.manifest_refusal) {
            (Some(path), _) => {
                // Count the failed import in the config report even when both limits fired.
                (self.on_refusal)(ReadRefusal::Config {
                    path: &path,
                    file_limited: reads.config_file_limited,
                });
                LookupError::ConfigLimit(path)
            }
            (None, Some(path)) => LookupError::Resolver(ResolveError::InvalidPackageConfig(path)),
            (None, None) => {
                if reads.discovery_failed {
                    // The rejected config can leave parsed manifests and bases behind.
                    self.resolver.clear_cache();
                }
                return result.map_err(LookupError::Resolver);
            }
        };
        // A refused lookup may cache a fallback or completed bases under its failed root.
        self.resolver.clear_cache();
        Err(refusal)
    }
}

/// Native filesystem with lookup-local accounting shared by the generated Nuxt resolver.
#[derive(Clone)]
struct ManifestFileSystem {
    inner: FileSystemOs,
    reads: Arc<Mutex<MetadataReads>>,
}

impl ManifestFileSystem {
    /// Access the shared lookup state, including from cloned generated resolvers.
    fn metadata_reads(&self) -> MutexGuard<'_, MetadataReads> {
        self.reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// End the manifest budget when config discovery returns or unwinds.
struct PackageDiscovery<'a>(&'a ManifestFileSystem);

impl Drop for PackageDiscovery<'_> {
    fn drop(&mut self) {
        self.0.metadata_reads().config_packages = None;
    }
}

/// Manifest reads remaining during one native config discovery operation.
struct ConfigPackageReads {
    attempts_left: usize,
    bytes_left: u64,
}

impl Default for ConfigPackageReads {
    fn default() -> Self {
        Self {
            attempts_left: 64,
            bytes_left: 8 * 1024 * 1024,
        }
    }
}

/// Remaining configuration work and the first refusal of each kind.
struct MetadataReads {
    config_reads_left: usize,
    config_bytes_left: u64,
    config_packages: Option<ConfigPackageReads>,
    discovery_failed: bool,
    manifest_refusal: Option<PathBuf>,
    config_refusal: Option<PathBuf>,
    config_file_limited: bool,
}

impl Default for MetadataReads {
    fn default() -> Self {
        Self {
            config_reads_left: 32,
            config_bytes_left: 8 * 1024 * 1024,
            config_packages: None,
            discovery_failed: false,
            manifest_refusal: None,
            config_refusal: None,
            config_file_limited: false,
        }
    }
}

impl MetadataReads {
    /// Retain the first refused manifest so fallback cannot override it.
    fn refuse_manifest(&mut self, path: &Path, error: &io::Error) {
        if error.kind() != io::ErrorKind::NotFound {
            self.manifest_refusal.get_or_insert_with(|| path.to_owned());
        }
    }

    /// Charge native package discovery while keeping ordinary manifest reads on their own policy.
    fn read_manifest(&mut self, path: &Path) -> io::Result<String> {
        let Some(budget) = self.config_packages.as_mut() else {
            return crate::package_json::read(path)
                .inspect_err(|error| self.refuse_manifest(path, error));
        };
        if budget.attempts_left == 0 || self.config_refusal.is_some() {
            return self.exhausted(path);
        }
        budget.attempts_left -= 1;
        let limit = budget.bytes_left.min(crate::package_json::MAX_BYTES);
        let mut bytes = Vec::new();
        let read =
            crate::package_json::read_regular_bytes(path, limit, "package manifest", &mut bytes);
        let refused_size = read
            .as_ref()
            .err()
            .and_then(crate::package_json::refused_size);
        let hit_budget = refused_size.is_some_and(|size| size > budget.bytes_left);
        budget.bytes_left = budget.bytes_left.saturating_sub(bytes.len() as u64);
        if hit_budget {
            if refused_size.is_some_and(|size| size > crate::package_json::MAX_BYTES) {
                self.manifest_refusal.get_or_insert_with(|| path.to_owned());
            }
            return self.exhausted(path);
        }
        read.and_then(|()| {
            String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
        .map_err(|error| crate::package_json::manifest_error(path, error))
        .inspect_err(|error| self.refuse_manifest(path, error))
    }

    /// Account each requested config read before handing any text to Oxc.
    fn read_config(&mut self, path: &Path) -> io::Result<String> {
        if self.config_reads_left == 0 || self.config_refusal.is_some() {
            return self.exhausted(path);
        }
        self.config_reads_left -= 1;
        let is_manifest = path.file_name().is_some_and(|name| name == "package.json");
        let (file_limit, description) = if is_manifest {
            (crate::package_json::MAX_BYTES, "package manifest")
        } else {
            (crate::config::MAX_CONFIG_FILE_BYTES, "TypeScript config")
        };
        let limit = self.config_bytes_left.min(file_limit);
        let mut bytes = Vec::new();
        let read = crate::package_json::read_regular_bytes(path, limit, description, &mut bytes);
        let size_error = read
            .as_ref()
            .err()
            .filter(|error| error.kind() == io::ErrorKind::FileTooLarge);
        let hit_budget = size_error.is_some_and(|error| {
            limit == self.config_bytes_left
                || (!is_manifest
                    && crate::package_json::refused_size(error)
                        .is_some_and(|size| size > self.config_bytes_left))
        });
        self.config_bytes_left = self.config_bytes_left.saturating_sub(bytes.len() as u64);
        if hit_budget {
            if is_manifest && limit == crate::package_json::MAX_BYTES {
                self.manifest_refusal.get_or_insert_with(|| path.to_owned());
            }
            return self.exhausted(path);
        }
        if !is_manifest && size_error.is_some() {
            self.config_file_limited = true;
            return self.exhausted(path);
        }
        let text = read.and_then(|()| FileSystemOs::validate_string(bytes));
        if is_manifest {
            return text
                .map_err(|error| crate::package_json::manifest_error(path, error))
                .inspect_err(|error| self.refuse_manifest(path, error));
        }
        text
    }

    /// Use the native terminal config-load path and retain the actual refusal for the caller.
    fn exhausted<T>(&mut self, path: &Path) -> io::Result<T> {
        self.config_refusal.get_or_insert_with(|| path.to_owned());
        // In 11.24.3 this ends auto discovery. Other I/O errors cause an ancestor fallback.
        Err(io::ErrorKind::NotFound.into())
    }
}

impl ManifestText for ManifestFileSystem {
    /// Share the working-tree manifest policy with Nuxt and native package resolution.
    fn manifest_text(&self, path: &Path) -> io::Result<String> {
        self.metadata_reads().read_manifest(path)
    }

    /// Reject a budget refusal even if native discovery returned an ancestor fallback.
    fn discover<T>(
        &self,
        read: impl FnOnce() -> Result<T, ResolveError>,
    ) -> Result<T, ResolveError> {
        self.metadata_reads().config_packages = Some(ConfigPackageReads::default());
        let _phase = PackageDiscovery(self);
        let result = read();
        let refusal = {
            let mut reads = self.metadata_reads();
            reads.discovery_failed |= result.is_err();
            reads.config_refusal.clone()
        };
        match refusal {
            Some(path) => Err(ResolveError::TsconfigNotFound(path)),
            None => result,
        }
    }
}

impl FileSystem for ManifestFileSystem {
    /// Constructs an independent filesystem for the resolver's generic default constructor.
    fn new() -> Self {
        Self {
            inner: FileSystemOs::new(),
            reads: Arc::default(),
        }
    }

    /// Uses the bounded UTF-8 reader for manifests; leaves other resolver data unchanged.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path.file_name().is_none_or(|name| name != "package.json") {
            return self.inner.read(path);
        }
        self.manifest_text(path).map(String::into_bytes)
    }

    /// Charge config text requested by Oxc, including inherited files with custom names.
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.metadata_reads().read_config(path)
    }

    /// Keeps the resolver's metadata and symlink semantics.
    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.inner.metadata(path)
    }

    /// Keeps metadata about a link distinct from metadata about its target.
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.inner.symlink_metadata(path)
    }

    /// Delegates platform-specific link normalization to Oxc.
    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        self.inner.read_link(path)
    }

    /// Retains canonical paths for workspace links and package-boundary checks.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
}

#[cfg(test)]
mod traversal_tests;

#[cfg(test)]
mod package_discovery_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Both resolver read interfaces enforce the manifest bound while preserving ordinary files.
    #[test]
    fn filesystem_contract_preserves_paths_and_bounds_manifest_reads() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let fs = ManifestFileSystem::new();
        let manifest = root.join("package.json");
        std::fs::write(&manifest, "{}").unwrap();
        assert_eq!(fs.read_to_string(&manifest).unwrap(), "{}");
        assert!(fs.metadata(&manifest).unwrap().is_file());
        assert!(fs.symlink_metadata(&manifest).unwrap().is_file());
        assert_eq!(
            fs.canonicalize(&manifest).unwrap(),
            manifest.canonicalize().unwrap()
        );
        assert!(fs.read_link(&manifest).is_err());
        std::fs::write(
            &manifest,
            " ".repeat(crate::package_json::MAX_BYTES as usize + 1),
        )
        .unwrap();
        assert_eq!(
            fs.read_to_string(&manifest).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs.reads.lock().unwrap().manifest_refusal, Some(manifest));
        let other = root.join("config.json");
        std::fs::write(&other, "{\"compilerOptions\":{}}").unwrap();
        assert_eq!(fs.read(&other).unwrap(), b"{\"compilerOptions\":{}}");
        assert_eq!(
            fs.read_to_string(&other).unwrap(),
            "{\"compilerOptions\":{}}"
        );
    }
}
