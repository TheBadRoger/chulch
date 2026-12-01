use super::{generation, instance, model::Generation};
use crate::{
    Loader,
    packs::metadata::{Entry, Layer},
    storage::{lock, paths::under, store},
    workspace::write_json,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MANIFEST: &str = "shared-mods.json";
const BRIDGE: &str = "chulch-discovery.jar";
const FORGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/forge.jar"));
const NEOFORGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/neoforge.jar"));

// The value is a display label. Only the digest identifies the selected object.
pub(crate) type Selection = BTreeMap<String, String>;

pub(crate) fn load(dir: &Path, pack: &Layer, upgrade: bool) -> Result<Selection> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Manifest {
        Hashes(Selection),
        Names(BTreeSet<String>),
    }
    let path = under(dir, MANIFEST)?;
    if !path.try_exists()? {
        return Ok(Selection::new());
    }
    let manifest =
        serde_json::from_reader(File::open(path)?).context("invalid shared-mods.json")?;
    let available: BTreeSet<_> = pack
        .entries
        .iter()
        .filter(|e| name(e).is_some())
        .map(|e| &e.blob.sha256)
        .collect();
    match manifest {
        Manifest::Hashes(selected) => {
            for hash in selected.keys() {
                crate::storage::paths::hash_id(hash, 64)?;
                ensure!(available.contains(hash), "unknown mod digest {hash}");
            }
            Ok(selected)
        }
        Manifest::Names(mut names) => {
            let mut selected = Selection::new();
            for entry in &pack.entries {
                if let Some(n) = name(entry)
                    && names.remove(n)
                    && !shadowed(dir, entry)?
                {
                    selected.insert(entry.blob.sha256.clone(), n.to_owned());
                }
            }
            ensure!(
                names.is_empty(),
                "unknown legacy mod in shared-mods.json: {:?}",
                names.first()
            );
            if upgrade {
                save(dir, &selected)?;
            }
            Ok(selected)
        }
    }
}

pub(crate) fn save(dir: &Path, names: &Selection) -> Result<()> {
    write_json(&under(dir, MANIFEST)?, names)
}

fn direct_discovery(g: &Generation) -> bool {
    matches!(
        (g.loader, g.minecraft.as_str(), g.loader_version.as_str()),
        (Loader::Forge, "1.20.1", "47.3.12" | "47.4.0" | "47.4.12")
            | (Loader::NeoForge, "1.21.1", "21.1.248")
            | (Loader::Fabric, "1.20.1", "0.16.0" | "0.16.9")
    )
}
fn name(entry: &Entry) -> Option<&str> {
    let name = entry.target.strip_prefix("game/mods/")?;
    (!name.contains('/') && name.to_ascii_lowercase().ends_with(".jar")).then_some(name)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Locator,
    ModsFolder,
}

fn route(root: &Path, g: &Generation, entry: &Entry) -> Result<Option<Route>> {
    let Some(name) = name(entry) else {
        return Ok(None);
    };
    if g.loader == Loader::Vanilla || name.eq_ignore_ascii_case(BRIDGE) || name.starts_with('.') {
        return Ok(None);
    }
    let file = File::open(store::path(root, &entry.blob)?)?;
    let Ok(mut jar) = zip::ZipArchive::new(file) else {
        return Ok(None);
    };
    if !direct_discovery(g) {
        return Ok(Some(Route::ModsFolder));
    }
    let descriptor = match g.loader {
        Loader::Fabric => "fabric.mod.json",
        Loader::Forge => "META-INF/mods.toml",
        Loader::NeoForge => "META-INF/neoforge.mods.toml",
        Loader::Vanilla => return Ok(None),
    };
    if jar.index_for_name(descriptor).is_none() {
        return Ok((g.loader != Loader::Fabric).then_some(Route::ModsFolder));
    }
    if g.loader == Loader::Forge && needs_jcplugin(&mut jar)? {
        return Ok(Some(Route::ModsFolder));
    }
    // Early service providers and explicit modules must remain visible to bootstrap discovery.
    if g.loader != Loader::Fabric
        && jar.file_names().any(|n| {
            n.ends_with("module-info.class")
                || n.strip_prefix("META-INF/services/").is_some_and(|s| {
                    ["cpw.mods.", "net.minecraftforge.", "net.neoforged."]
                        .iter()
                        .any(|p| s.starts_with(p))
                })
        })
    {
        return Ok(Some(Route::ModsFolder));
    }
    Ok(Some(Route::Locator))
}

pub(crate) fn eligible(root: &Path, g: &Generation, entry: &Entry) -> Result<Option<String>> {
    Ok(route(root, g, entry)?.and_then(|_| name(entry).map(String::from)))
}

// JCPlugin finds its clients by scanning game/mods before Forge calls our locator.
fn needs_jcplugin<R: Read + io::Seek>(jar: &mut zip::ZipArchive<R>) -> Result<bool> {
    let Some(index) = jar.index_for_name("META-INF/MANIFEST.MF") else {
        return Ok(false);
    };
    let mut bytes = Vec::new();
    jar.by_index(index)?.take(65537).read_to_end(&mut bytes)?;
    for line in bytes.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Ok(false);
        }
        if line
            .split(|&b| b == b':')
            .next()
            .is_some_and(|key| key.eq_ignore_ascii_case(b"JCPluginVersion"))
        {
            return Ok(true);
        }
    }
    Ok(bytes.len() > 65536)
}

fn shadowed(dir: &Path, entry: &Entry) -> Result<bool> {
    Ok(under(dir, &entry.target)?.try_exists()?
        || under(dir, &format!("{}.disabled", entry.target))?.try_exists()?)
}

pub(crate) fn active<'a>(
    root: &Path,
    dir: &Path,
    g: &Generation,
    pack: &'a Layer,
) -> Result<Vec<&'a Entry>> {
    let mut selected = load(dir, pack, false)?;
    let mut result = vec![];
    for entry in &pack.entries {
        if name(entry).is_some() && selected.remove(&entry.blob.sha256).is_some() {
            if shadowed(dir, entry)? && route(root, g, entry)? == Some(Route::ModsFolder) {
                continue;
            }
            result.push(entry);
        }
    }
    // A player can drop the same JAR into mods under a different filename.
    // Only read private files whose length could match a managed candidate.
    if !result.is_empty() {
        let sizes: BTreeSet<_> = result.iter().map(|e| e.blob.size).collect();
        let mut local = BTreeSet::new();
        for item in fs::read_dir(under(dir, "game/mods")?)? {
            let item = item?;
            let p = item.path();
            if !p.extension().is_some_and(|s| s.eq_ignore_ascii_case("jar")) {
                continue;
            }
            let meta = fs::symlink_metadata(&p)?;
            if meta.is_file()
                && !crate::storage::paths::linked(&meta)
                && sizes.contains(&meta.len())
            {
                local.insert(store::fingerprint(&p)?.sha256);
            }
        }
        result.retain(|entry| !local.contains(&entry.blob.sha256));
    }
    Ok(result)
}

/// Publish the manifest before removing duplicates. A leftover private file shadows
/// its manifest entry, including after a crash or an interrupted migration.
pub fn share_mods(root: &Path, id: &str, preview: bool) -> Result<(usize, u64)> {
    let _store = lock(&under(root, "store.lock")?, true)?;
    let dir = instance(root, id)?;
    let _run = lock(&under(&dir, "run.lock")?, false)?;
    let g = generation(root, &dir)?;
    let pack: Layer = store::record(
        root,
        "layers",
        g.layers.get(2).context("missing pack layer")?,
    )?;
    let mut selected = load(&dir, &pack, !preview)?;
    let mut candidates = vec![];
    let mut bytes = 0;
    for entry in &pack.entries {
        if name(entry).is_none() {
            continue;
        }
        let local = under(&dir, &entry.target)?;
        if !local.is_file()
            || under(&dir, &format!("{}.disabled", entry.target))?.try_exists()?
            || fs::metadata(&local)?.len() != entry.blob.size
            || store::fingerprint(&local)? != entry.blob
        {
            continue;
        }
        if let Some(name) = eligible(root, &g, entry)? {
            store::copy_checked(root, &entry.blob, io::sink())?;
            if !preview {
                store::promote_jar(root, &entry.blob, &name)?;
            }
            selected.insert(entry.blob.sha256.clone(), name);
            candidates.push((local, &entry.blob));
            bytes += entry.blob.size;
        }
    }
    if !preview && !candidates.is_empty() {
        save(&dir, &selected)?;
        for (path, blob) in &candidates {
            // The external editor may have changed a file during the scan.
            if store::fingerprint(path)? == **blob {
                fs::remove_file(path)?;
            } else {
                anyhow::bail!("mod changed during migration: {}", path.display());
            }
        }
    }
    Ok((candidates.len(), bytes))
}

pub fn private_mods(root: &Path, id: &str) -> Result<()> {
    let _store = lock(&under(root, "store.lock")?, true)?;
    let dir = instance(root, id)?;
    let _run = lock(&under(&dir, "run.lock")?, false)?;
    let g = generation(root, &dir)?;
    let pack: Layer = store::record(
        root,
        "layers",
        g.layers.get(2).context("missing pack layer")?,
    )?;
    cleanup_early(&dir)?;
    for entry in active(root, &dir, &g, &pack)? {
        restore_private(root, &dir, entry)?;
    }
    save(&dir, &Selection::new())
}

fn restore_private(root: &Path, dir: &Path, entry: &Entry) -> Result<()> {
    let mut path = under(dir, &entry.target)?;
    if path.try_exists()? {
        path = under(dir, &format!("game/mods/{}.jar", entry.blob.sha256))?;
    }
    let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
    store::copy_checked(root, &entry.blob, &mut temp)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn owned_bridge(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(BRIDGE))
        && fs::symlink_metadata(path).is_ok_and(|m| {
            m.is_file()
                && !crate::storage::paths::linked(&m)
                && (m.len() == FORGE.len() as u64
                    || m.len() == NEOFORGE.len() as u64
                    || matches!(m.len(), 3552 | 4255))
        })
        && fs::read(path).is_ok_and(|b| {
            b == FORGE
                || b == NEOFORGE
                || matches!(
                    store::id(&b).as_str(),
                    "ce62052a5304d26d911d87ea3fc97cc349d7c6da156ca2af49a2759d3d685229"
                        | "d252a724cfab1d8501bb193827a1b5a727fa133b4fd252b34cf82aa73f6bdf2a"
                )
        })
}

const EARLY_RECEIPT: &str = "early-mods-run.json";

fn cleanup_early(dir: &Path) -> Result<()> {
    let receipt = under(dir, EARLY_RECEIPT)?;
    if !receipt.try_exists()? {
        return Ok(());
    }
    let mods = under(dir, "game/mods")?;
    let entries: Selection = serde_json::from_reader(File::open(&receipt)?)?;
    for (digest, name) in entries {
        crate::storage::paths::hash_id(&digest, 64)?;
        crate::storage::paths::component(&name)?;
        ensure!(
            name.to_ascii_lowercase().ends_with(".jar"),
            "unexpected early mod filename"
        );
        let path = under(&mods, &name)?;
        if path.try_exists()? && store::fingerprint(&path)?.sha256 == digest {
            fs::remove_file(path)?;
        }
    }
    fs::remove_file(receipt)?;
    Ok(())
}

pub(crate) struct Bridge {
    provider: Option<PathBuf>,
    instance: PathBuf,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some(path) = &self.provider
            && owned_bridge(path)
        {
            let _ = fs::remove_file(path);
        }
        if let Err(e) = cleanup_early(&self.instance) {
            eprintln!("Early mod cleanup incomplete: {e:#}");
        }
    }
}

pub(crate) fn discovery(
    root: &Path,
    dir: &Path,
    view: &Path,
    g: &Generation,
    pack: &Layer,
    args: &mut crate::LaunchArguments,
) -> Result<Option<Bridge>> {
    load(dir, pack, true)?;
    cleanup_early(dir)?;
    if !direct_discovery(g) {
        let old_provider = under(dir, &format!("game/mods/{BRIDGE}"))?;
        if owned_bridge(&old_provider) {
            fs::remove_file(old_provider)?;
        }
    }
    let entries = active(root, dir, g, pack)?;
    if entries.is_empty() {
        return Ok(None);
    }
    ensure!(
        g.loader != Loader::Vanilla,
        "unsupported shared mod loader; run 'chulch instance private-mods'"
    );
    let list = view.join("shared-mods.list");
    let mut file = File::create_new(&list)?;
    let mut early = Vec::new();
    let mut listed = 0;
    for entry in entries {
        if route(root, g, entry)? == Some(Route::ModsFolder) {
            early.push(entry);
            continue;
        }
        store::copy_checked(root, &entry.blob, io::sink())?;
        let path = store::path(root, &entry.blob)?;
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jar")),
            "shared mod object is not a JAR"
        );
        writeln!(file, "{}", path.to_str().context("non-Unicode mod path")?)?;
        listed += 1;
    }
    drop(file);
    let mut guard = Bridge {
        provider: None,
        instance: dir.to_owned(),
    };
    if !early.is_empty() {
        let receipt: Selection = early
            .iter()
            .map(|e| (e.blob.sha256.clone(), name(e).unwrap().into()))
            .collect();
        write_json(&under(dir, EARLY_RECEIPT)?, &receipt)?;
        for entry in early {
            let dest = under(dir, &entry.target)?;
            let mut tmp = NamedTempFile::new_in(view)?;
            store::copy_checked(root, &entry.blob, &mut tmp)?;
            tmp.persist_noclobber(dest)?;
        }
    }
    if listed == 0 {
        return Ok(Some(guard));
    }
    if g.loader == Loader::Fabric {
        // Relative to game/, so a path-list separator in the workspace name is harmless.
        let run = view
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid run directory")?;
        args.jvm.push(format!(
            "-Dfabric.addMods=@../../../work/{run}/shared-mods.list"
        ));
        return Ok(None);
    }
    let bytes = if g.loader == Loader::Forge {
        FORGE
    } else {
        NEOFORGE
    };
    let dest = under(dir, &format!("game/mods/{BRIDGE}"))?;
    if dest.try_exists()? {
        ensure!(
            owned_bridge(&dest),
            "discovery provider filename already in use: {}",
            dest.display()
        );
        if fs::read(&dest)? != bytes {
            fs::remove_file(&dest)?;
        }
    }
    if !dest.try_exists()? {
        let mut temp = NamedTempFile::new_in(dest.parent().unwrap())?;
        temp.write_all(bytes)?;
        temp.persist_noclobber(&dest)?;
    }
    args.jvm
        .push(format!("-Dchulch.modList={}", list.display()));
    guard.provider = Some(dest);
    Ok(Some(guard))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jcplugin_clients_are_identified_by_the_main_manifest_section() -> Result<()> {
        for (manifest, expected) in [
            (
                "Manifest-Version: 1.0\r\njcpluginversion: 4.0.4\r\n\r\n",
                true,
            ),
            (
                "Manifest-Version: 1.0\n\nName: nested.jar\nJCPluginVersion: 4.0.4\n",
                false,
            ),
        ] {
            let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            writer.start_file(
                "META-INF/MANIFEST.MF",
                zip::write::SimpleFileOptions::default(),
            )?;
            writer.write_all(manifest.as_bytes())?;
            let mut jar = zip::ZipArchive::new(writer.finish()?)?;
            assert_eq!(needs_jcplugin(&mut jar)?, expected);
        }
        Ok(())
    }
}
