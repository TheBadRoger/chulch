use crate::storage::paths::{hash_id, under};
use anyhow::{Context, Result, ensure};
use ring::digest::{self, SHA1_FOR_LEGACY_USE_ONLY, SHA256};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Blob {
    pub sha256: String,
    pub size: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn id(bytes: &[u8]) -> String {
    hex(digest::digest(&SHA256, bytes).as_ref())
}

fn raw_path(root: &Path, blob: &Blob) -> Result<PathBuf> {
    hash_id(&blob.sha256, 64)?;
    under(
        root,
        &format!("store/blobs/sha256/{}/{}", &blob.sha256[..2], blob.sha256),
    )
}

pub(crate) fn asset_map(root: &Path, blob: &Blob) -> Result<PathBuf> {
    hash_id(&blob.sha256, 64)?;
    under(
        root,
        &format!("store/asset-map/{}/{}", &blob.sha256[..2], blob.sha256),
    )
}

pub(crate) fn asset_object(root: &Path, sha1: &str) -> Result<PathBuf> {
    hash_id(sha1, 40)?;
    under(root, &format!("store/assets/objects/{}/{sha1}", &sha1[..2]))
}

pub(crate) fn path(root: &Path, blob: &Blob) -> Result<PathBuf> {
    let raw = raw_path(root, blob)?;
    if raw.try_exists()? {
        return Ok(raw);
    }
    let dir = raw.with_extension("mod");
    crate::storage::paths::no_link(&dir)?;
    if dir.try_exists()? {
        let mut entries = fs::read_dir(&dir)?;
        if let Some(entry) = entries.next().transpose()? {
            ensure!(
                entries.next().is_none(),
                "ambiguous mod object {}",
                blob.sha256
            );
            let name = entry.file_name();
            let name = name.to_str().context("invalid mod object filename")?;
            ensure!(
                name.to_ascii_lowercase().ends_with(".jar"),
                "invalid mod object filename"
            );
            return under(&dir, name);
        }
    }
    let index = under(root, &format!("store/assets/indexes/{}.json", blob.sha256))?;
    if index.try_exists()? {
        return Ok(index);
    }
    let mapping = library_map(root, blob)?;
    if mapping.try_exists()? {
        let relative = fs::read_to_string(mapping)?;
        return under(&under(root, "store/libraries")?, &relative);
    }
    match fs::read_to_string(asset_map(root, blob)?) {
        Ok(id) => asset_object(root, &id),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(raw),
        Err(e) => Err(e.into()),
    }
}

fn library_map(root: &Path, blob: &Blob) -> Result<PathBuf> {
    hash_id(&blob.sha256, 64)?;
    under(
        root,
        &format!("store/library-map/{}/{}", &blob.sha256[..2], blob.sha256),
    )
}

/// Establish a stable Maven path under the exclusive store lock. Never replace another
/// generation's binding. The caller keeps a private library layout for conflicting plans.
pub(crate) fn publish_library(root: &Path, relative: &str, blob: &Blob) -> Result<()> {
    let source = path(root, blob)?;
    let dest = under(&under(root, "store/libraries")?, relative)?;
    // The launch planner has already verified every occupied Maven path under this lock.
    if source == dest {
        return Ok(());
    }
    ensure!(
        fingerprint(&source)? == *blob,
        "damaged library {}",
        blob.sha256
    );
    if source == raw_path(root, blob)? {
        let map = library_map(root, blob)?;
        // Keep the first published spelling as the CAS lookup even when one artifact has aliases.
        if !map.try_exists()? {
            fs::create_dir_all(map.parent().unwrap())?;
            let mut tmp = NamedTempFile::new_in(map.parent().unwrap())?;
            tmp.write_all(relative.as_bytes())?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(&map)?;
        } else {
            let bound = under(&under(root, "store/libraries")?, &fs::read_to_string(&map)?)?;
            publish_path(root, blob, &source, &bound)?;
            return publish_path(root, blob, &bound, &dest);
        }
    }
    publish_path(root, blob, &source, &dest)
}

// Keep already published loader paths usable if identical bytes serve two formats.
// Only an unnamed CAS blob may move. Other roles need a verified compatibility copy.
pub(crate) fn publish_path(root: &Path, blob: &Blob, source: &Path, dest: &Path) -> Result<()> {
    if source == dest {
        return Ok(());
    }
    if dest.try_exists()? {
        ensure!(
            fingerprint(dest)? == *blob,
            "content conflict at {}",
            dest.display()
        );
        return Ok(());
    }
    fs::create_dir_all(dest.parent().unwrap())?;
    if source == raw_path(root, blob)? {
        fs::rename(source, dest)?;
    } else {
        let mut tmp = NamedTempFile::new_in(dest.parent().unwrap())?;
        ensure!(
            stream(source, &mut tmp, None)? == *blob,
            "damaged blob {}",
            blob.sha256
        );
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(dest)?;
    }
    Ok(())
}

/// Called under the exclusive store lock. A rename publishes the only copy under a
/// loader-readable name. Every generation still refers to the same content digest.
pub(crate) fn promote_jar(root: &Path, blob: &Blob, name: &str) -> Result<()> {
    let raw = path(root, blob)?;
    if raw
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
    {
        return Ok(());
    }
    let dir = raw_path(root, blob)?.with_extension("mod");
    let dest = under(&dir, name)?.with_extension("jar");
    crate::storage::paths::no_link(&dest)?;
    publish_path(root, blob, &raw, &dest)
}

pub(crate) fn stream(source: &Path, mut output: impl Write, sha1: Option<&str>) -> Result<Blob> {
    let mut input = File::open(source).with_context(|| format!("open {}", source.display()))?;
    let mut internal = digest::Context::new(&SHA256);
    let mut upstream = sha1.map(|_| digest::Context::new(&SHA1_FOR_LEGACY_USE_ONLY));
    let mut size = 0;
    let mut buf = [0; 64 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let bytes = &buf[..n];
        internal.update(bytes);
        if let Some(hash) = &mut upstream {
            hash.update(bytes);
        }
        output.write_all(bytes)?;
        size += n as u64;
    }
    if let Some(hash) = upstream {
        ensure!(
            Some(hex(hash.finish().as_ref()).as_str()) == sha1,
            "source SHA-1 mismatch: {}",
            source.display()
        );
    }
    Ok(Blob {
        sha256: hex(internal.finish().as_ref()),
        size,
    })
}

pub(crate) fn copy_checked(root: &Path, blob: &Blob, output: impl Write) -> Result<()> {
    let source = path(root, blob)?;
    ensure!(
        stream(&source, output, None)? == *blob,
        "damaged blob {}",
        blob.sha256
    );
    Ok(())
}

pub(crate) fn fingerprint(path: &Path) -> Result<Blob> {
    stream(path, io::sink(), None)
}

pub(crate) fn ingest(
    root: &Path,
    source: &Path,
    sha1: Option<&str>,
    size: Option<u64>,
) -> Result<Blob> {
    let mut tmp = NamedTempFile::new_in(under(root, "work")?)?;
    let blob = stream(source, &mut tmp, sha1)?;
    ensure!(
        size.is_none_or(|n| n == blob.size),
        "source size mismatch: {}",
        source.display()
    );
    let dest = path(root, &blob)?;
    fs::create_dir_all(dest.parent().unwrap())?;
    if dest.try_exists()? {
        copy_checked(root, &blob, io::sink())?;
    } else {
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(dest)?;
    }
    Ok(blob)
}

pub(crate) fn publish_json(root: &Path, folder: &str, record: &impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(record)?;
    let key = id(&bytes);
    let path = under(root, &format!("{folder}/{key}.json"))?;
    fs::create_dir_all(path.parent().unwrap())?;
    if path.try_exists()? {
        ensure!(fs::read(path)? == bytes, "damaged record {key}");
    } else {
        let mut file = NamedTempFile::new_in(under(root, "work")?)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
    }
    Ok(key)
}

pub(crate) fn record<T: serde::de::DeserializeOwned>(
    root: &Path,
    folder: &str,
    key: &str,
) -> Result<T> {
    hash_id(key, 64)?;
    let bytes = fs::read(under(root, &format!("{folder}/{key}.json"))?)?;
    ensure!(id(&bytes) == key, "damaged record {key}");
    Ok(serde_json::from_slice(&bytes)?)
}
