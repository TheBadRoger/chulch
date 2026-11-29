use super::fixture::{Fixture, pack_zip, write};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

#[test]
fn curseforge_offline_cache_survives_uninstall_and_preserves_changed_copies() -> Result<()> {
    let f = Fixture::new()?;
    f.install("base")?;
    let archive = f._dir.path().join("curse.zip");
    let manual = f.root.join("packs/curseforge-files");
    let relative = "123/456/supplement.jar";
    write(&manual, relative, b"unique supplement")?;
    pack_zip(
        &archive,
        "manifest.json",
        &json!({
            "manifestType":"minecraftModpack","manifestVersion":1,
            "minecraft":{"version":"1.20.1","modLoaders":[{"id":"fabric-0.16.9"}]},
            "files":[{"projectID":123,"fileID":456,"required":true}]
        }),
        &[],
    )?;
    let install = |id: &str, dir: Option<&std::path::Path>| {
        chulch::install_pack_with_options(&f.root, id, &archive, None, dir, false, true)
    };
    assert!(install("missing", None).is_err());
    let original = manual.join(relative);
    // The supplement is already cached when base resolution fails.
    let empty_base = f._dir.path().join("empty-base");
    fs::create_dir(&empty_base)?;
    assert!(
        chulch::install_pack_with_options(
            &f.root,
            "bad-base",
            &archive,
            Some(&empty_base),
            Some(&manual),
            false,
            true
        )
        .is_err()
    );
    assert!(f.root.join("store/curseforge.json").is_file());
    assert!(original.is_file());
    let external = f._dir.path().join("downloads");
    write(&external, relative, b"unique supplement")?;
    let changed = original.with_file_name("changed.jar");
    fs::write(&changed, b"modified")?;
    write(&manual, "999/888/unindexed.jar", b"unique supplement")?;
    install("first", Some(&external))?;
    assert!(!original.exists());
    assert_eq!(fs::read(external.join(relative))?, b"unique supplement");
    assert_eq!(fs::read(&changed)?, b"modified");
    assert!(manual.join("999/888/unindexed.jar").is_file());
    // Simulate a workspace created before the index existed.
    write(&manual, relative, b"unique supplement")?;
    fs::remove_file(f.root.join("store/curseforge.json"))?;
    assert_eq!(chulch::curse_cache::index_installed(&f.root)?, 1);
    assert!(!original.exists());
    assert_eq!(chulch::curse_cache::index_installed(&f.root)?, 0);
    chulch::uninstall(&f.root, "first", true)?;
    assert_eq!(fs::read(&changed)?, b"modified");
    assert!(!original.exists());
    fs::rename(&manual, f._dir.path().join("manual-away"))?;
    install("second", None)?;
    assert_eq!(
        fs::read(f.root.join("instances/second/game/mods/supplement.jar"))?,
        b"unique supplement"
    );
    chulch::uninstall(&f.root, "second", true)?;
    let index: Value = serde_json::from_slice(&fs::read(f.root.join("store/curseforge.json"))?)?;
    let hash = index["123/456"]["blob"]["sha256"].as_str().unwrap();
    fs::remove_file(
        f.root
            .join("store/blobs/sha256")
            .join(&hash[..2])
            .join(hash),
    )?;
    write(&manual, relative, b"unique supplement")?;
    assert_eq!(chulch::curse_cache::index_installed(&f.root)?, 0);
    assert_eq!(fs::read(&original)?, b"unique supplement");
    assert_eq!(chulch::maintenance::verify(&f.root)?.issues.len(), 1);
    assert!(install("broken", None).is_err());
    assert_eq!(chulch::list(&f.root)?, ["base"]);
    Ok(())
}

#[test]
fn curseforge_zips_reinstall_in_their_game_directories() -> Result<()> {
    let f = Fixture::new()?;
    f.install("base")?;
    let manual = f.root.join("packs/curseforge-files");
    let mut refs = vec![];
    for (id, name, member) in [
        (1, "shaders", "shaders/world0/program.fsh"),
        (2, "textures", "assets/example/texture.png"),
    ] {
        let folder = manual.join(format!("5/{id}"));
        fs::create_dir_all(&folder)?;
        pack_zip(
            &folder.join(format!("{name}.zip")),
            "pack.mcmeta",
            &json!({}),
            &[(member, b"example")],
        )?;
        refs.push(json!({"projectID":5,"fileID":id,"required":true}));
    }
    let pack = f._dir.path().join("collection.zip");
    pack_zip(
        &pack,
        "manifest.json",
        &json!({
            "manifestType":"minecraftModpack","manifestVersion":1,
            "minecraft":{"version":"1.20.1","modLoaders":[{"id":"fabric-0.16.9"}]}, "files": refs
        }),
        &[],
    )?;
    let before = chulch::maintenance::usage(&f.root)?;
    assert!(before.manual_bytes > 0);
    chulch::install_pack_with_options(&f.root, "first", &pack, None, Some(&manual), false, true)?;
    let after = chulch::maintenance::usage(&f.root)?;
    assert_eq!(after.manual_bytes, 0);
    assert_eq!(
        after.workspace_bytes,
        after.store_bytes
            + after.private_bytes_by_instance.values().sum::<u64>()
            + after.runtime_copy_bytes
            + after.pack_bytes
            + after.backup_bytes
            + after.other_bytes
    );
    chulch::install_pack_with_options(&f.root, "second", &pack, None, None, false, true)?;
    for path in [
        "game/shaderpacks/shaders.zip",
        "game/resourcepacks/textures.zip",
    ] {
        let instances = f.root.join("instances");
        assert_eq!(
            fs::read(instances.join("first").join(path))?,
            fs::read(instances.join("second").join(path))?
        );
    }
    Ok(())
}

#[test]
fn archive_loaders_keep_distinct_launch_plans_for_the_same_version() -> Result<()> {
    let f = Fixture::new()?;
    let mc = "1.20.1";
    let version = "1.2.3";
    for (from, to) in [
        ("vanilla.json", "versions/1.20.1/1.20.1.json"),
        ("client.jar", "versions/1.20.1/1.20.1.jar"),
    ] {
        write(&f.source, to, &fs::read(f.source.join(from))?)?;
    }
    for (kind, id, format) in [
        ("forge", "1.20.1-forge-1.2.3", "manifest.json"),
        ("neoforge", "neoforge-1.2.3", "modrinth.index.json"),
    ] {
        let main = format!("example.{kind}.Client");
        let profile = json!({"id":id,"inheritsFrom":mc,"mainClass":main,
            "libraries":[{"name":"example:platform:1:client"}],
            "arguments":{"game":["--launchTarget",kind],"jvm":[{"rules":[{"action":"allow","os":{"name":"windows"}}],"value":["-Ddir=${library_directory}"]},{"rules":[{"action":"allow","os":{"name":"linux"}}],"value":"-Dwrong=true"}]}});
        write(
            &f.source,
            &format!("versions/{id}/{id}.json"),
            &serde_json::to_vec(&profile)?,
        )?;
        write(
            &f.source,
            "libraries/example/platform/1/platform-1-client.jar",
            b"client library",
        )?;
        let manifest = if kind == "forge" {
            json!({"manifestType":"minecraftModpack","manifestVersion":1,"minecraft":{"version":mc,"modLoaders":[{"id":format!("forge-{version}")}]},"files":[]})
        } else {
            json!({"formatVersion":1,"game":"minecraft","dependencies":{"minecraft":mc,"neoforge":version},"files":[]})
        };
        let pack = f._dir.path().join(format!("{kind}.zip"));
        pack_zip(&pack, format, &manifest, &[])?;
        chulch::install_pack(&f.root, kind, &pack, Some(&f.source), None, false)?;
        let clone = format!("{kind}-copy");
        chulch::install_pack(&f.root, &clone, &pack, None, None, false)?;
        let info = chulch::info(&f.root, &clone)?;
        assert_eq!(info.loader.name().to_ascii_lowercase(), kind);
        assert_eq!(info.loader_version, version);
        let reference: Value = serde_json::from_slice(&fs::read(
            f.root.join("instances").join(&clone).join("profile.json"),
        )?)?;
        let generation: Value =
            serde_json::from_slice(&fs::read(f.root.join("generations").join(format!(
                "{}.json",
                reference["generation"].as_str().unwrap()
            )))?)?;
        assert_eq!(generation["mainClass"], main);
        assert!(
            generation["arguments"]["jvm"]
                .as_array()
                .unwrap()
                .contains(&json!("-Ddir=${library_directory}"))
        );
        assert!(
            !generation["arguments"]["jvm"]
                .as_array()
                .unwrap()
                .contains(&json!("-Dwrong=true"))
        );
        assert_eq!(
            generation["arguments"]["game"].as_array().unwrap().last(),
            Some(&json!(kind))
        );
    }
    Ok(())
}

#[test]
fn rejects_zip_traversal_before_creating_an_instance() -> Result<()> {
    let f = Fixture::new()?;
    let archive = f._dir.path().join("bad.zip");
    pack_zip(
        &archive,
        "manifest.json",
        &json!({}),
        &[("overrides/../outside", b"x")],
    )?;
    let err = chulch::install_pack(&f.root, "bad", &archive, None, None, false).unwrap_err();
    assert!(err.to_string().contains("unsafe Windows path component"));
    assert!(chulch::list(&f.root)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "downloads the Fabric pack in CHULCH_TEST_PACK and its base game into a temporary workspace"]
fn installs_public_pack_into_empty_workspace() -> Result<()> {
    let pack = PathBuf::from(std::env::var_os("CHULCH_TEST_PACK").context("set CHULCH_TEST_PACK")?);
    let tmp = tempfile::tempdir_in("target")?;
    let output = Command::new(env!("CARGO_BIN_EXE_chulch"))
        .env("APPDATA", tmp.path())
        .env_remove("CHULCH_SOURCE")
        .env_remove("MCDOCKER_SOURCE")
        .arg("--workspace")
        .arg(tmp.path().join("workspace"))
        .arg("install")
        .arg(pack)
        .args(["--id", "public-pack"])
        .status()?;
    anyhow::ensure!(output.success(), "public pack installation failed");
    assert_eq!(
        chulch::list(&tmp.path().join("workspace"))?,
        ["public-pack"]
    );
    Ok(())
}
