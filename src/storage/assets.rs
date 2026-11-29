use super::{
    paths::{hash_id, under},
    store,
};
use crate::packs::metadata::{Layer, Role};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

/// Match Mojang's object ID to a previously published and verified SHA-256 object.
pub(crate) fn cached_object(root: &Path, sha1: &str, size: u64) -> Result<Option<store::Blob>> {
    let path = store::asset_object(root, sha1)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let blob = store::stream(&path, io::sink(), Some(sha1))?;
    ensure!(blob.size == size, "incorrect cached asset size: {sha1}");
    ensure!(
        fs::read(store::asset_map(root, &blob)?)? == sha1.as_bytes(),
        "cached asset SHA-256 mismatch: {sha1}"
    );
    Ok(Some(blob))
}

pub(crate) fn publish_object(root: &Path, blob: &store::Blob, src: &Path, id: &str) -> Result<()> {
    let dest = store::asset_object(root, id)?;
    record_mapping(&store::asset_map(root, blob)?, id)?;
    store::publish_path(root, blob, src, &dest)
}

fn record_mapping(map: &Path, digest: &str) -> Result<()> {
    if map.try_exists()? {
        ensure!(
            fs::read(map)? == digest.as_bytes(),
            "conflicting asset digest at {}",
            map.display()
        );
    } else {
        let parent = map.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut tmp = NamedTempFile::new_in(parent)?;
        tmp.write_all(digest.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(map)?;
    }
    Ok(())
}

fn index_map(root: &Path, sha1: &str) -> Result<PathBuf> {
    hash_id(sha1, 40)?;
    under(root, &format!("store/asset-index-map/{sha1}"))
}

pub(crate) fn index_path(root: &Path, sha256: &str) -> Result<PathBuf> {
    hash_id(sha256, 64)?;
    under(root, &format!("store/assets/indexes/{sha256}.json"))
}

pub(crate) fn cached_index(root: &Path, sha1: &str, size: u64) -> Result<Option<store::Blob>> {
    let hash = match fs::read_to_string(index_map(root, sha1)?) {
        Ok(hash) => hash,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let path = index_path(root, &hash)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let blob = store::stream(&path, io::sink(), Some(sha1))?;
    ensure!(
        blob.sha256 == hash && blob.size == size,
        "damaged cached asset index {hash}"
    );
    Ok(Some(blob))
}

pub(crate) fn publish_index(
    root: &Path,
    blob: &store::Blob,
    sha1: Option<&str>,
) -> Result<PathBuf> {
    let dest = index_path(root, &blob.sha256)?;
    store::publish_path(root, blob, &store::path(root, blob)?, &dest)?;
    if let Some(sha1) = sha1 {
        record_mapping(&index_map(root, sha1)?, &blob.sha256)?;
    }
    Ok(dest)
}

/// Publish the layout that Minecraft opens directly. Callers hold the exclusive
/// store lock. Publishing the lookup before the rename keeps interrupted moves readable.
pub(crate) fn prepare(root: &Path, layer: &Layer, index_name: &str) -> Result<String> {
    let index_target = format!("assets/indexes/{index_name}.json");
    let mut index = None;
    for entry in layer.entries.iter().filter(|e| e.role == Role::Asset) {
        let blob = &entry.blob;
        let src = store::path(root, blob)?;
        if entry.target.starts_with("assets/indexes/")
            && (entry.target == index_target || index_name == blob.sha256)
        {
            ensure!(
                index.replace(blob.sha256.clone()).is_none(),
                "duplicate asset index"
            );
            ensure!(
                store::stream(&src, io::sink(), entry.sha1.as_deref())? == *blob,
                "damaged asset index {}",
                blob.sha256
            );
            publish_index(root, blob, entry.sha1.as_deref())?;
        } else {
            let rel = entry
                .target
                .strip_prefix("assets/objects/")
                .context("unexpected asset target")?;
            let (prefix, id) = rel.split_once('/').context("invalid asset object path")?;
            hash_id(id, 40)?;
            ensure!(prefix == &id[..2], "incorrect asset prefix");
            ensure!(
                store::stream(&src, io::sink(), Some(id))? == *blob,
                "damaged asset {}",
                blob.sha256
            );
            publish_object(root, blob, &src, id)?;
        }
    }
    index.context("asset index missing from the game layer")
}
