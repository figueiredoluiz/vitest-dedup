//! Nuxt's generated TypeScript configuration, without evaluating project code.

use crate::confine::ordinary_path as resolver_path;
use oxc_resolver::{FileMetadata, FileSystem, Resolution, ResolveError, ResolverGeneric};
use std::io;
use std::path::{Path, PathBuf};

/// Nuxt's supported configuration filenames, used as project markers only.
pub(crate) const CONFIG_NAMES: [&str; 5] = [
    "nuxt.config.ts",
    "nuxt.config.js",
    "nuxt.config.mjs",
    "nuxt.config.mts",
    "nuxt.config.cjs",
];

const LEGACY: &str = r#"{"extends":"./.nuxt/tsconfig.json"}"#;
const CONTEXTS: &str = r#"{"files":[],"references":[
    {"path":"./.nuxt/tsconfig.app.json"},
    {"path":"./.nuxt/tsconfig.server.json"},
    {"path":"./.nuxt/tsconfig.shared.json"},
    {"path":"./.nuxt/tsconfig.node.json"}
]}"#;

/// Apply the selected source view's policy during config discovery and Nuxt marker reads.
pub(super) trait ManifestText: FileSystem {
    /// Read and decode the manifest.
    fn manifest_text(&self, path: &Path) -> io::Result<String> {
        self.read_to_string(path)
    }

    /// Run one native config discovery operation before resolving any ordinary imports.
    fn discover<T>(
        &self,
        read: impl FnOnce() -> Result<T, ResolveError>,
    ) -> Result<T, ResolveError> {
        read()
    }
}

/// The importer and specifier whose configuration selects one resolution request.
pub(super) type ImportRequest<'a> = (&'a Path, &'a str);

/// Preserve automatic discovery first; only an unconfigured Nuxt project gets a fallback.
pub(super) fn resolve_file<F: ManifestText + Clone + 'static>(
    resolver: &ResolverGeneric<F>,
    fs: &F,
    request: ImportRequest<'_>,
    root: &Path,
) -> Result<Resolution, ResolveError> {
    let (from, specifier) = request;
    let from = resolver_path(from);
    let from = from.as_ref();
    if fs.discover(|| resolver.find_tsconfig(from))?.is_some() {
        return resolver.resolve_file(from, specifier);
    }
    match generated_resolver(fs, from, root)? {
        Some(generated) => {
            // Select the importer's config while package metadata reads are still bounded.
            fs.discover(|| generated.find_tsconfig(from))?;
            generated.resolve_file(from, specifier)
        }
        None => resolver.resolve_file(from, specifier),
    }
}

/// Read the selected TypeScript configuration's import emission settings.
pub(super) fn emit_options<F: ManifestText + Clone + 'static>(
    resolver: &ResolverGeneric<F>,
    fs: &F,
    from: &Path,
    root: &Path,
) -> Result<super::EmitOptions, ResolveError> {
    let from = resolver_path(from);
    let from = from.as_ref();
    let config = if let Some(config) = fs.discover(|| resolver.find_tsconfig(from))? {
        Some(config)
    } else if let Some(generated) = generated_resolver(fs, from, root)? {
        fs.discover(|| generated.find_tsconfig(from))?
    } else {
        None
    };
    Ok(config.map_or_else(super::EmitOptions::default, |config| {
        let options = &config.compiler_options;
        super::EmitOptions {
            verbatim: options.verbatim_module_syntax == Some(true),
            jsx: options.jsx.clone(),
            factory: options.jsx_factory.clone(),
            fragment: options.jsx_fragment_factory.clone(),
            decorator_metadata: options.experimental_decorators == Some(true)
                && options.emit_decorator_metadata == Some(true),
        }
    }))
}

/// A resolver with Nuxt's generated configuration when normal discovery found none.
fn generated_resolver<F: ManifestText + Clone + 'static>(
    fs: &F,
    from: &Path,
    root: &Path,
) -> Result<Option<ResolverGeneric<GeneratedConfig<F>>>, ResolveError> {
    let Some(project) = project(fs, from, root)? else {
        return Ok(None);
    };
    // A legacy Nuxt server config can exist on its own. App/shared/node configurations mark
    // the solution layout; all four references must load, just as in Nuxt's documented root.
    let mut contexts = false;
    for name in ["app", "shared", "node"] {
        contexts |= is_file(fs, &project.join(format!(".nuxt/tsconfig.{name}.json")))?;
    }
    let validation_path = generated_config_path(fs, from, &project);
    let generated_fs = GeneratedConfig {
        inner: fs.clone(),
        config: Some((
            project.join("tsconfig.json"),
            if contexts { CONTEXTS } else { LEGACY },
        )),
    };
    // A fresh resolver prevents an absent-config cache entry from hiding this virtual file,
    // and avoids retaining a separate cache for every project in a long-lived process.
    let generated = ResolverGeneric::new_with_file_system(generated_fs, super::resolve::options());
    // Auto discovery skips I/O failures; validate using its cache key when it can reach this root.
    fs.discover(|| generated.resolve_tsconfig(validation_path))?;
    Ok(Some(generated))
}

/// Match the importer's discovery path to the virtual config's canonical project.
fn generated_config_path<F: FileSystem>(fs: &F, from: &Path, project: &Path) -> PathBuf {
    let ordinary = resolver_path(project);
    // Ordinary projects already use the same directory spelling in both operations.
    let directory = if from.starts_with(ordinary.as_ref()) {
        ordinary.as_ref()
    } else {
        from.ancestors()
            .skip(1)
            .find(|path| {
                fs.canonicalize(path)
                    .is_ok_and(|directory| directory == project)
            })
            .unwrap_or(ordinary.as_ref())
    };
    directory.join("tsconfig.json")
}

/// The closest recognized project, bounded by the analysis root and nested package boundaries.
fn project<F: ManifestText>(
    fs: &F,
    from: &Path,
    root: &Path,
) -> Result<Option<PathBuf>, ResolveError> {
    let Ok(root) = fs.canonicalize(root) else {
        return Ok(None);
    };
    let Some(parent) = from.parent() else {
        return Ok(None);
    };
    let Ok(directory) = fs.canonicalize(parent) else {
        return Ok(None);
    };
    for directory in directory
        .ancestors()
        .take_while(|path| path.starts_with(&root))
    {
        if let Some(nuxt) = project_boundary(fs, directory)? {
            return Ok(nuxt.then(|| directory.to_owned()));
        }
    }
    Ok(None)
}

/// A boundary stops ascent; its value records whether that directory establishes Nuxt ownership.
fn project_boundary<F: ManifestText>(fs: &F, directory: &Path) -> io::Result<Option<bool>> {
    // An existing user config remains authoritative even when it excludes this file or
    // could not be read by automatic discovery. No generated config overrides that choice.
    let config = directory.join("tsconfig.json");
    match fs.symlink_metadata(&config) {
        Err(error) if is_absent(fs, &config, &error) => {}
        _ => return Ok(Some(false)),
    }
    for name in CONFIG_NAMES {
        if is_file(fs, &directory.join(name))? {
            return Ok(Some(true));
        }
    }
    let manifest = directory.join("package.json");
    if is_file(fs, &manifest)? {
        let text = fs.manifest_text(&manifest)?;
        return Ok(Some(declares_nuxt(&text)));
    }
    Ok(None)
}

/// Only the supported dependency tables establish Nuxt package ownership.
fn declares_nuxt(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .is_some_and(|value| {
            ["dependencies", "devDependencies", "optionalDependencies"]
                .into_iter()
                .any(|field| {
                    value
                        .get(field)
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|table| table.contains_key("nuxt"))
                })
        })
}

/// Foreign metadata error kinds need independent absence evidence from the same source view.
fn is_absent<F: FileSystem>(fs: &F, path: &Path, error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || matches!(fs.canonicalize(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Missing entries are ordinary absence; other source-authority failures stay errors.
fn is_file<F: FileSystem>(fs: &F, path: &Path) -> io::Result<bool> {
    match fs.metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if is_absent(fs, path, &error) => Ok(false),
        Err(error) => Err(error),
    }
}

/// One virtual root config; all generated content and metadata still use the selected view.
struct GeneratedConfig<F> {
    inner: F,
    config: Option<(PathBuf, &'static str)>,
}

impl<F: FileSystem> GeneratedConfig<F> {
    /// Only the absent project root config has synthetic content.
    fn content(&self, path: &Path) -> Option<&'static str> {
        self.config
            .as_ref()
            .filter(|(config, _)| {
                config == path
                    || (path.file_name() == config.file_name()
                        && path
                            .parent()
                            .and_then(|parent| self.inner.canonicalize(parent).ok())
                            .as_deref()
                            == config.parent())
            })
            .map(|(_, text)| *text)
    }
}

impl<F: FileSystem> FileSystem for GeneratedConfig<F> {
    /// Default construction never manufactures a generated config or changes source authority.
    fn new() -> Self {
        Self {
            inner: F::new(),
            config: None,
        }
    }

    /// Generated files retain the underlying reader's size and package-manifest checks.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.content(path).map_or_else(
            || self.inner.read(path),
            |text| Ok(text.as_bytes().to_vec()),
        )
    }

    /// Expose only the synthetic root text; real files use the original text reader.
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.content(path).map_or_else(
            || self.inner.read_to_string(path),
            |text| Ok(text.to_owned()),
        )
    }

    /// Let automatic discovery see the in-memory root as a regular file.
    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.content(path).map_or_else(
            || self.inner.metadata(path),
            |_| Ok(FileMetadata::new(true, false, false)),
        )
    }

    /// The virtual root is not a link; other entries keep their original link identity.
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        self.content(path).map_or_else(
            || self.inner.symlink_metadata(path),
            |_| Ok(FileMetadata::new(true, false, false)),
        )
    }

    /// No generated link targets are invented.
    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        self.inner.read_link(path)
    }

    /// The synthetic root is already under the source authority's canonical project directory.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.content(path).map_or_else(
            || self.inner.canonicalize(path),
            |_| {
                Ok(self
                    .config
                    .as_ref()
                    .expect("synthetic content has an identity")
                    .0
                    .clone())
            },
        )
    }
}

#[cfg(test)]
mod tests;
