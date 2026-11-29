use super::fixture::{Fixture, write};
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn shared_mods_use_one_named_object_and_preserve_local_choices() -> Result<()> {
    let mut f = Fixture::new()?;
    super::fixture::pack_zip(
        &f.source.join("a.jar"),
        "fabric.mod.json",
        &json!({"id":"sample"}),
        &[],
    )?;
    let data = fs::read(f.source.join("a.jar"))?;
    f.recipe["packFiles"] = json!([{"role":"mod","source":"a.jar","target":"mods/demo.jar"}]);
    fs::write(&f.manifest, serde_json::to_vec(&f.recipe)?)?;
    f.install("first")?;
    f.install("second")?;
    let dir = f.root.join("instances/first/game/mods");
    let private = dir.join("demo.jar");
    assert!(!private.exists());
    assert_eq!(
        chulch::maintenance::usage(&f.root)?.private_bytes_by_instance["first"],
        0
    );
    assert!(chulch::maintenance::verify(&f.root)?.issues.is_empty());
    let count = || -> Result<usize> { Ok(chulch::maintenance::list_sizes(&f.root)?[0].mod_count) };
    assert_eq!(count()?, 1);
    let manifest = f.root.join("instances/first/shared-mods.json");
    let mut refs: std::collections::BTreeMap<String, String> =
        serde_json::from_slice(&fs::read(&manifest)?)?;
    let (hash, label) = refs.iter_mut().next().unwrap();
    assert_eq!(hash.len(), 64);
    *label = "different-display-name.jar".into();
    fs::write(&manifest, serde_json::to_vec(&refs)?)?;
    assert_eq!(count()?, 1);
    chulch::private_mods(&f.root, "first")?;
    assert_eq!(fs::read(&private)?, data);
    assert_eq!(
        chulch::share_mods(&f.root, "first", true)?,
        (1, data.len() as u64)
    );
    assert!(private.is_file());
    fs::write(&private, b"edited")?;
    assert_eq!(chulch::share_mods(&f.root, "first", false)?, (0, 0));
    assert_eq!(fs::read(&private)?, b"edited");
    fs::rename(&private, dir.join("demo.jar.disabled"))?;
    assert_eq!(chulch::share_mods(&f.root, "first", false)?, (0, 0));
    assert_eq!(count()?, 0);
    fs::remove_file(dir.join("demo.jar.disabled"))?;
    assert_eq!(chulch::share_mods(&f.root, "first", false)?, (0, 0));
    fs::write(&private, &data)?;
    assert_eq!(
        chulch::share_mods(&f.root, "first", false)?,
        (1, data.len() as u64)
    );
    assert_eq!(chulch::share_mods(&f.root, "first", false)?, (0, 0));
    assert!(!private.exists());
    fs::write(dir.join("renamed.jar"), &data)?;
    assert_eq!(count()?, 1);
    fs::remove_file(dir.join("renamed.jar"))?;
    fs::write(&private, b"override")?;
    assert_eq!(count()?, 2);
    chulch::private_mods(&f.root, "first")?;
    assert_eq!(count()?, 2);
    assert_eq!(fs::read(private)?, b"override");
    assert_eq!(chulch::maintenance::list_sizes(&f.root)?[1].mod_count, 1);
    let second = f.root.join("instances/second");
    let manifest = second.join("shared-mods.json");
    fs::write(&manifest, br#"["demo.jar"]"#)?;
    chulch::migrate_workspace(&f.root)?;
    let migrated: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    assert_eq!(
        migrated.as_object().unwrap().keys().next(),
        refs.keys().next()
    );
    fs::write(&manifest, br#"["demo.jar"]"#)?;
    fs::write(second.join("game/mods/demo.jar.disabled"), &data)?;
    chulch::migrate_workspace(&f.root)?;
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(manifest)?)?,
        json!({})
    );
    Ok(())
}

#[test]
fn indexes_share_by_content_across_versions_and_remain_distinct_under_the_same_name() -> Result<()>
{
    let f = Fixture::new()?;
    let vpath = f.source.join("vanilla.json");
    let mut vanilla: Value = serde_json::from_slice(&fs::read(&vpath)?)?;
    let obj = b"sample audio";
    let identity = super::fixture::identity(obj);
    let sha1 = identity["sha1"].as_str().unwrap();
    let object = format!("objects/{}/{sha1}", &sha1[..2]);
    write(&f.source, &format!("assets/{object}"), obj)?;
    for (id, version, key) in [
        ("a", "5", "sound/a"),
        ("b", "6", "sound/a"),
        ("c", "5", "sound/c"),
    ] {
        let index = serde_json::to_vec(&json!({"objects":{(key):{"hash":sha1,"size":obj.len()}}}))?;
        vanilla["assetIndex"] = super::fixture::identity(&index);
        vanilla["assetIndex"]["id"] = json!(version);
        if id != "b" {
            write(&f.source, &format!("assets/indexes/{version}.json"), &index)?;
        }
        fs::write(&vpath, serde_json::to_vec(&vanilla)?)?;
        f.install(id)?;
        if id == "a" {
            // The other installations must resolve this object from the shared store.
            fs::remove_file(f.source.join("assets").join(&object))?;
        }
    }
    let before = chulch::maintenance::usage(&f.root)?.store_bytes;
    for _ in 0..2 {
        assert_eq!(chulch::migrate_workspace(&f.root)?, 3);
        assert_eq!(chulch::maintenance::usage(&f.root)?.store_bytes, before);
        assert!(chulch::maintenance::verify(&f.root)?.issues.is_empty());
    }
    let assets = f.root.join("store/assets");
    assert_eq!(fs::read(assets.join(&object))?, obj);
    let indexes = fs::read_dir(assets.join("indexes"))?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(indexes.len(), 2);
    for file in indexes {
        let bytes = fs::read(file.path())?;
        let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(file.file_name().to_str().unwrap(), format!("{hex}.json"));
    }
    fs::write(assets.join(object), b"broken audio")?;
    assert!(f.install("damaged").is_err());
    assert!(!f.root.join("instances/damaged").exists());
    Ok(())
}

#[test]
fn concurrent_imports_share_bytes_and_preserve_private_files() -> Result<()> {
    let f = Fixture::new()?;
    std::thread::scope(|s| -> Result<()> {
        let a = s.spawn(|| f.install("alpha"));
        f.install("beta")?;
        a.join().unwrap()
    })?;
    assert_eq!(chulch::list(&f.root)?, ["alpha", "beta"]);
    assert_eq!(f.blobs()?.len(), 5);
    let alpha = f.root.join("instances/alpha/game");
    let beta = f.root.join("instances/beta/game");
    fs::write(alpha.join("mods/a.jar"), b"changed")?;
    fs::write(alpha.join("options.txt"), b"settings")?;
    write(&alpha, "saves/world/level.dat", b"save")?;
    assert_eq!(fs::read(alpha.join("mods/b.jar"))?, b"mod");
    assert_eq!(fs::read(beta.join("mods/a.jar"))?, b"mod");
    assert_eq!(fs::read(beta.join("options.txt"))?, b"initial");
    assert!(!beta.join("saves/world/level.dat").exists());
    assert!(f.install("alpha").is_err());
    assert_eq!(fs::read(alpha.join("options.txt"))?, b"settings");
    Ok(())
}

#[test]
fn maintenance_counts_shared_objects_once_and_names_affected_instances() -> Result<()> {
    let f = Fixture::new()?;
    f.install("alpha")?;
    f.install("beta")?;
    let blobs = f.blobs()?;
    let expected = blobs
        .iter()
        .map(|p| fs::metadata(p).unwrap().len())
        .sum::<u64>();
    let original = chulch::maintenance::usage(&f.root)?;
    write(
        &f.root,
        "instances/alpha/game/saves/test/level.dat",
        b"save",
    )?;
    write(&f.root, "work/run-test/client.jar", b"client")?;
    write(&f.root, "work/install-test/file", b"unrelated")?;
    let usage = chulch::maintenance::usage(&f.root)?;
    assert_eq!(
        (usage.store_bytes, usage.referenced_bytes, usage.saved_bytes),
        (expected, expected, expected)
    );
    let sizes = chulch::maintenance::list_sizes(&f.root)?;
    for row in sizes {
        assert_eq!(row.layer_bytes, expected);
        assert_eq!(
            row.content_bytes,
            usage.private_bytes_by_instance[&row.info.id]
        );
    }
    assert_eq!(usage.runtime_copy_bytes, 6);
    assert_eq!(
        usage.private_bytes_by_instance["alpha"],
        original.private_bytes_by_instance["alpha"] + 4
    );
    assert_eq!(
        usage.private_bytes_by_instance["beta"],
        original.private_bytes_by_instance["beta"]
    );
    let report = chulch::maintenance::verify(&f.root)?;
    assert_eq!(report.checked_objects, blobs.len());
    assert!(report.issues.is_empty());

    fs::remove_file(&blobs[0])?;
    let mut corrupt = fs::read(&blobs[1])?;
    corrupt[0] ^= 1;
    fs::write(&blobs[1], corrupt)?;
    let output = Command::new(env!("CARGO_BIN_EXE_chulch"))
        .arg("--workspace")
        .arg(&f.root)
        .args(["verify", "--json"])
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout)?;
    let issues = report["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    for issue in issues {
        assert_eq!(issue["instances"], json!(["alpha", "beta"]));
    }
    fs::write(f.root.join("instances/alpha/profile.json"), b"invalid")?;
    let report = chulch::maintenance::verify(&f.root)?;
    assert_eq!(report.issues.len(), 3);
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.file.ends_with("alpha/profile.json"))
    );
    Ok(())
}

#[test]
fn integrity_failures_never_publish_a_partial_instance() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.source.join("client.jar"), b"cut")?;
    assert!(
        f.install("first")
            .unwrap_err()
            .to_string()
            .contains("SHA-1")
    );
    assert!(chulch::list(&f.root)?.is_empty());
    fs::write(f.source.join("client.jar"), b"client")?;
    f.install("first")?;
    let blob = f
        .blobs()?
        .into_iter()
        .find(|p| fs::read(p).unwrap() == b"mod")
        .unwrap();
    fs::write(blob, b"bad")?;
    assert!(
        f.install("second")
            .unwrap_err()
            .to_string()
            .contains("damaged blob")
    );
    assert_eq!(chulch::list(&f.root)?, ["first"]);
    Ok(())
}

#[test]
fn unsupported_schema_and_unsafe_or_colliding_targets_are_rejected() -> Result<()> {
    let mut f = Fixture::new()?;
    for target in [
        "mods/A.jar",
        "mods/AUX.jar",
        "mods/a.jar:stream",
        "mods/../escape.jar",
        "/outside",
    ] {
        f.recipe["packFiles"][1]["target"] = json!(target);
        fs::write(&f.manifest, serde_json::to_vec(&f.recipe)?)?;
        assert!(f.install("bad").is_err(), "{target}");
        assert!(chulch::list(&f.root)?.is_empty());
    }
    f.recipe["packFiles"] = json!([
        {"role":"template","source":"options.txt","target":"config/Example/a.txt"},
        {"role":"template","source":"options.txt","target":"config/example/b.txt"}
    ]);
    fs::write(&f.manifest, serde_json::to_vec(&f.recipe)?)?;
    assert!(
        f.install("bad")
            .unwrap_err()
            .to_string()
            .contains("directory case collision")
    );
    f.recipe["schemaVersion"] = json!(2);
    fs::write(&f.manifest, serde_json::to_vec(&f.recipe)?)?;
    assert!(
        format!("{:#}", f.install("future").unwrap_err()).contains("unsupported schemaVersion 2")
    );
    Ok(())
}
