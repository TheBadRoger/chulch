use crate::{
    instances,
    packs::metadata::Layer,
    storage::{
        lock,
        paths::{component, hash_id, under},
        store::{self, Blob},
    },
    workspace::write_json,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

const INDEX: &str = "store/curseforge.json";
pub(crate) const MANUAL: &str = "packs/curseforge-files";

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Folder {
    #[default]
    Mods,
    Resourcepacks,
    Shaderpacks,
}

impl Folder {
    pub fn detect(name: &str, path: &Path) -> Result<Self> {
        if name.to_ascii_lowercase().ends_with(".jar") {
            return Ok(Self::Mods);
        }
        ensure!(
            name.to_ascii_lowercase().ends_with(".zip"),
            "unsupported CurseForge file: {name}"
        );
        let zip = zip::ZipArchive::new(fs::File::open(path)?)?;
        let shader = zip
            .file_names()
            .any(|n| n.starts_with("shaders/") && !n.ends_with('/'));
        let resources = zip.index_for_name("pack.mcmeta").is_some()
            && zip
                .file_names()
                .any(|n| n.starts_with("assets/") && !n.ends_with('/'));
        match (shader, resources) {
            (true, false) => Ok(Self::Shaderpacks),
            (false, true) => Ok(Self::Resourcepacks),
            _ => anyhow::bail!("unrecognized or ambiguous CurseForge ZIP: {name}"),
        }
    }
    pub fn path(self) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::Resourcepacks => "resourcepacks",
            Self::Shaderpacks => "shaderpacks",
        }
    }
}

pub(crate) fn supported_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("jar") || s.eq_ignore_ascii_case("zip"))
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Cached {
    #[serde(default)]
    pub folder: Folder,
    pub name: String,
    pub blob: Blob,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_urls: Vec<String>,
}

pub(crate) type Index = BTreeMap<String, Cached>;

fn validate(ids: &str, file: &Cached) -> Result<()> {
    let (project, version) = ids.split_once('/').context("invalid CurseForge identity")?;
    for n in [project, version] {
        ensure!(
            n.parse::<u64>()?.to_string() == n,
            "invalid CurseForge identity"
        );
    }
    component(&file.name)?;
    ensure!(
        file.name
            .to_ascii_lowercase()
            .ends_with(if matches!(file.folder, Folder::Mods) {
                ".jar"
            } else {
                ".zip"
            }),
        "invalid cached filename"
    );
    hash_id(&file.blob.sha256, 64)
}

pub(crate) fn load(root: &Path) -> Result<Index> {
    let file = match fs::File::open(under(root, INDEX)?) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Index::new()),
        Err(e) => return Err(e.into()),
    };
    let index: Index = serde_json::from_reader(file).context("read CurseForge cache index")?;
    for (ids, file) in &index {
        validate(ids, file)?;
    }
    Ok(index)
}

pub(crate) fn save(root: &Path, index: &Index) -> Result<()> {
    write_json(&under(root, INDEX)?, index)
}

/// Seed installations made before the persistent cache existed from their locked pack layers.
pub fn index_installed(root: &Path) -> Result<usize> {
    let store_lock = lock(&under(root, "store.lock")?, true)?;
    let mut index = load(root)?;
    let previous = index.len();
    for id in instances::list(root)? {
        let g = instances::generation(root, &instances::instance(root, &id)?)?;
        let layer: Layer = store::record(
            root,
            "layers",
            g.layers.get(2).context("missing pack layer")?,
        )?;
        for entry in layer.entries {
            let Some(ids) = entry.source.strip_prefix("curseforge:") else {
                continue;
            };
            let (folder, name) = entry
                .target
                .strip_prefix("game/")
                .and_then(|s| s.split_once('/'))
                .context("invalid CurseForge target")?;
            let folder = match folder {
                "mods" => Folder::Mods,
                "resourcepacks" => Folder::Resourcepacks,
                "shaderpacks" => Folder::Shaderpacks,
                _ => anyhow::bail!("invalid CurseForge target folder"),
            };
            let cached = Cached {
                folder,
                name: name.into(),
                blob: entry.blob,
                sha1: entry.sha1,
                source_urls: entry.source_urls,
            };
            validate(ids, &cached)?;
            if let Some(known) = index.get(ids) {
                ensure!(
                    known.blob == cached.blob,
                    "conflicting content for CurseForge {ids}"
                );
            } else {
                store::copy_checked(root, &cached.blob, io::sink())?;
                index.insert(ids.into(), cached);
            }
        }
    }
    if index.len() != previous {
        save(root, &index)?;
    }
    drop(store_lock);
    reclaim(root);
    Ok(index.len() - previous)
}

/// Cleanup is best effort after the instance or rebuilt index has been published.
pub(crate) fn reclaim(root: &Path) {
    match clean(root, true) {
        Ok(result) => {
            for warning in result.warnings {
                eprintln!("{warning}");
            }
            if !result.files.is_empty() {
                eprintln!(
                    "Reclaimed {} duplicate CurseForge files ({} bytes).",
                    result.files.len(),
                    result.bytes
                );
            }
        }
        Err(e) => eprintln!("CurseForge cleanup incomplete: {e:#}"),
    }
}

#[derive(Default)]
pub struct Cleanup {
    pub files: Vec<PathBuf>,
    pub bytes: u64,
    pub warnings: Vec<String>,
}

pub fn clean(root: &Path, apply: bool) -> Result<Cleanup> {
    let _lock = if apply {
        Some(lock(&under(root, "store.lock")?, true)?)
    } else {
        crate::maintenance::read_lock(root)?
    };
    let mut result = Cleanup::default();
    let manual = under(root, MANUAL)?;
    if !manual.try_exists()? {
        return Ok(result);
    }
    for (ids, cached) in load(root)? {
        let scan = || -> Result<_> {
            let dir = under(&manual, &ids)?;
            match fs::read_dir(dir) {
                Ok(files) => Ok(Some(files)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            }
        };
        let entries = match scan() {
            Ok(Some(entries)) => entries,
            Ok(None) => continue,
            Err(e) => {
                result
                    .warnings
                    .push(format!("Skipped CurseForge {ids}: {e:#}"));
                continue;
            }
        };
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(e) => {
                    result
                        .warnings
                        .push(format!("Skipped entry for CurseForge {ids}: {e}"));
                    continue;
                }
            };
            match clean_file(root, &path, &cached, apply) {
                Ok(true) => {
                    result.bytes += cached.blob.size;
                    result.files.push(path);
                }
                Ok(false) => {}
                Err(e) => result
                    .warnings
                    .push(format!("Skipped {}: {e:#}", path.display())),
            }
        }
    }
    Ok(result)
}

fn clean_file(root: &Path, path: &Path, cached: &Cached, apply: bool) -> Result<bool> {
    if !fs::symlink_metadata(path)?.is_file() || !supported_file(path) {
        return Ok(false);
    }
    crate::storage::paths::no_link(path)?;
    if store::fingerprint(path)? != cached.blob {
        anyhow::bail!("content differs from cached object");
    }
    store::copy_checked(root, &cached.blob, io::sink())?;
    if apply {
        // Move the candidate aside before the final hash check. A failure or interruption
        // leaves recoverable bytes beside the original, never in an auto-deleting tempdir.
        let (handle, staged) = tempfile::Builder::new()
            .prefix(".chulch-clean-")
            .tempfile_in(path.parent().context("missing supplement directory")?)?
            .keep()?;
        drop(handle);
        if let Err(e) = fs::rename(path, &staged) {
            fs::remove_file(&staged)?;
            return Err(e.into());
        }
        let remove_verified = || -> Result<()> {
            ensure!(
                store::fingerprint(&staged)? == cached.blob,
                "file changed during cleanup"
            );
            Ok(fs::remove_file(&staged)?)
        };
        if let Err(e) = remove_verified() {
            // Restore the name without overwriting a file created since the rename.
            if fs::hard_link(&staged, path).is_ok() && fs::remove_file(&staged).is_ok() {
                return Err(e);
            }
            return Err(e.context(format!("retained at {}", staged.display())));
        }
    }
    Ok(true)
}
