use super::fixture::{Fixture, write};
use anyhow::{Context, Result};
use std::{fs, path::Path, path::PathBuf, process::Command};

#[test]
#[ignore = "set CHULCH_TEST_JAVA to java.exe from a Windows x64 JDK 17"]
fn shared_packs_reach_the_client_on_launch_and_quick() -> Result<()> {
    let a = Fixture::new()?;
    let b = Fixture::new()?;
    let tmp = a._dir.path();
    let java = PathBuf::from(std::env::var_os("CHULCH_TEST_JAVA").context("CHULCH_TEST_JAVA")?);
    let bin = java.parent().unwrap();
    fs::write(
        tmp.join("KnotClient.java"),
        r#"
package net.fabricmc.loader.impl.launch.knot;
import java.nio.file.*;
import java.util.Arrays;
public class KnotClient {
    public static void main(String[] args) throws Exception {
        String candidates = System.getProperty("fabric.addMods");
        if (candidates == null || !candidates.startsWith("@"))
            throw new AssertionError("Fabric needs its mod discovery system property");
        var paths = Files.readAllLines(Path.of(candidates.substring(1)));
        var argv = Arrays.asList(args);
        var assets = Path.of(argv.get(argv.indexOf("--assetsDir") + 1));
        var client = Arrays.stream(System.getProperty("java.class.path").split(java.io.File.pathSeparator))
                .map(Path::of).filter(p -> p.endsWith("1.20.1.jar")).findFirst().orElseThrow();
        if (!client.startsWith(assets.getParent()) || !Files.readString(client).equals("client"))
            throw new AssertionError("expected the original client JAR in the shared store");
        Files.writeString(Path.of("observed-client.txt"), client.toString());
        var index = argv.get(argv.indexOf("--assetIndex") + 1);
        if (!index.matches("[0-9a-f]{64}") || !Files.isRegularFile(assets.resolve("indexes/" + index + ".json"))
                || !assets.endsWith(Path.of("store", "assets")))
            throw new AssertionError("expected the shared content-addressed index");
        if (paths.size() != 1 || !Files.isRegularFile(Path.of(paths.get(0))) || Files.exists(Path.of("mods/a.jar")))
            throw new AssertionError("expected one shared mod JAR");
        boolean active = net.minecraft.server.packs.repository.FolderRepositorySource.containsPublicPack();
        if (Files.exists(Path.of("resourcepacks/Test.zip"))) throw new AssertionError("unexpected private copy");
        var loaderLibrary = Path.of(KnotClient.class.getProtectionDomain().getCodeSource().getLocation().toURI());
        if (loaderLibrary.startsWith(assets.getParent().resolve("libraries")) == Boolean.getBoolean("fixture.conflict"))
            throw new AssertionError("expected a shared Maven path: " + loaderLibrary);
        boolean shader = Files.exists(Path.of("shaderpacks/Sky/shaders/basic.fsh"));
        if (active != shader || active != Boolean.parseBoolean(System.getenv("EXPECT_PACKS")))
            throw new AssertionError("shared packs in game directory");
        if (Arrays.asList(args).contains("--quickPlaySingleplayer") != Files.exists(Path.of("saves/World")))
            throw new AssertionError("quick play arguments");
        Files.writeString(Path.of("observed-jvm.txt"), System.getProperty("fixture.jvm", ""));
        Files.write(Path.of("jvm-options.txt"), java.lang.management.ManagementFactory.getRuntimeMXBean().getInputArguments());
        Files.write(Path.of("observed-game.txt"), Arrays.asList(args));
    }
}"#,
    )?;
    fs::write(
        tmp.join("FolderRepositorySource.java"),
        r#"
package net.minecraft.server.packs.repository;
import java.nio.file.*;
import java.util.function.BiConsumer;
public class FolderRepositorySource {
    static void discoverPacks(Path dir, boolean unused, BiConsumer<Path, Boolean> found) throws Exception {
        try (var paths = Files.newDirectoryStream(dir)) {
            for (var p : paths) found.accept(p, p.isAbsolute());
        }
    }
    public static boolean containsPublicPack() throws Exception {
        var dir = Files.createDirectories(Path.of("resourcepacks"));
        boolean[] result = {false};
        discoverPacks(dir, false, (p, absolute) -> {
            if (p.endsWith("Test.zip") && absolute && Files.isRegularFile(p)) result[0] = true;
        });
        return result[0];
    }
}"#,
    )?;
    fs::write(
        tmp.join("EarlyClient.java"),
        r#"
package net.fabricmc.loader.impl.launch.knot;
import java.nio.file.*;
public class EarlyClient {
    public static void main(String[] args) throws Exception {
        var file = Path.of("mods/early.jar");
        if (!Files.isRegularFile(file)) throw new AssertionError("missing early JAR");
        try (var jar = new java.util.jar.JarFile(file.toFile())) {
            if (jar.getEntry("META-INF/mods.toml") == null)
                throw new AssertionError("incorrect early JAR contents");
        }
        if (Files.exists(Path.of("mods/chulch-discovery.jar")) || System.getProperty("chulch.modList") != null)
            throw new AssertionError("folder-only launch unexpectedly installed a locator");
        if (Boolean.getBoolean("fixture.edit")) Files.writeString(file, "private edit");
        if (Boolean.getBoolean("fixture.fail")) System.exit(19);
    }
}"#,
    )?;
    assert!(
        Command::new(bin.join("javac.exe"))
            .current_dir(tmp)
            .args([
                "-d",
                ".",
                "KnotClient.java",
                "FolderRepositorySource.java",
                "EarlyClient.java"
            ])
            .status()?
            .success()
    );
    let jar = "libraries/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar";
    assert!(
        Command::new(bin.join("jar.exe"))
            .current_dir(tmp)
            .arg("cf")
            .arg(a.source.join(jar))
            .arg("net")
            .status()?
            .success()
    );
    fs::copy(a.source.join(jar), b.source.join(jar))?;
    for fixture in [&a, &b] {
        super::fixture::pack_zip(
            &fixture.source.join("a.jar"),
            "fabric.mod.json",
            &serde_json::json!({"id":"sample"}),
            &[],
        )?;
    }
    a.install("first")?;
    a.install("sibling")?;
    b.install("second")?;
    write(
        &b.root,
        "instances/second/game/saves/World/level.dat",
        b"save",
    )?;
    let pool = tmp.join("public packs");
    let run = |root: &Path, args: &[&str], active: bool| -> Result<String> {
        let output = Command::new(env!("CARGO_BIN_EXE_chulch"))
            .arg("--workspace")
            .arg(root)
            .args(args)
            .env("APPDATA", tmp.join("profile"))
            .env("EXPECT_PACKS", active.to_string())
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    };
    run(
        &a.root,
        &["resources", "use", pool.to_str().unwrap()],
        false,
    )?;
    let displayed = run(&b.root, &["resources", "show"], false)?;
    assert_eq!(Path::new(&displayed).canonicalize()?, pool.canonicalize()?);
    write(&pool, "resourcepacks/Test.zip", b"test")?;
    write(&pool, "shaderpacks/Sky/shaders/basic.fsh", b"shader")?;
    write(
        tmp,
        "profile/chulch/launcher.toml",
        br#"[jvm-default]
max_memory = "320M"
[game-default]
width = 900
height = 720
[account]
offline_name = "GlobalPlayer"
"#,
    )?;
    let java = java.to_str().unwrap();
    let java_line = toml::Value::String(java.to_owned());
    let instance_settings = format!(
        r#"[jvm]
java = {java_line}
max_memory = "256M"
extra = "-Dfixture.jvm=saved -Xmx512M"
[game]
width = 1280
fullscreen = false
extra = '--width=800 --fullscreen --label "saved value"'
"#
    );
    write(
        &a.root,
        "instances/first/launch-args.toml",
        instance_settings.as_bytes(),
    )?;
    assert!(run(&a.root, &["java", "first"], false)?.contains("17"));
    run(
        &a.root,
        &[
            "launch",
            "first",
            "--jvm-arg=-Dfixture.jvm=one shot",
            "--jvm-arg=-XX:MaxHeapSize=768M",
            "--",
            "--width",
            "640",
            "--test",
            "two words",
        ],
        true,
    )?;
    let first = a.root.join("instances/first/game");
    assert_eq!(
        fs::read_to_string(first.join("observed-jvm.txt"))?,
        "one shot"
    );
    let args = fs::read_to_string(first.join("observed-game.txt"))?;
    assert!(args.lines().any(|s| s == "GlobalPlayer"));
    assert!(
        args.lines()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|p| p == ["--height", "720"])
    );
    assert_eq!(args.lines().filter(|a| *a == "--width").count(), 1);
    assert!(
        args.lines()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|p| p == ["--width", "1280"])
    );
    assert!(
        !args
            .lines()
            .any(|a| matches!(a, "640" | "--width=800" | "--fullscreen"))
    );
    let jvm = fs::read_to_string(first.join("jvm-options.txt"))?;
    assert_eq!(
        jvm.lines()
            .filter(|s| s.starts_with("-Xmx") || s.starts_with("-XX:MaxHeapSize="))
            .collect::<Vec<_>>(),
        ["-Xmx256M"]
    );
    assert!(args.lines().collect::<Vec<_>>().ends_with(&[
        "--label",
        "saved value",
        "--test",
        "two words"
    ]));
    run(
        &b.root,
        &[
            "quick",
            "second",
            "World",
            "--java",
            java,
            "--jvm-arg=-Dfixture.jvm=quick",
            "--",
            "--quick-test",
        ],
        true,
    )?;
    let second = b.root.join("instances/second/game");
    assert_eq!(
        fs::read_to_string(second.join("observed-jvm.txt"))?,
        "quick"
    );
    assert!(
        fs::read_to_string(second.join("observed-game.txt"))?
            .lines()
            .collect::<Vec<_>>()
            .ends_with(&["--quickPlaySingleplayer", "World", "--quick-test"])
    );
    run(&b.root, &["resources", "clear"], false)?;
    run(&a.root, &["launch", "first", "--java", java], false)?;
    run(&a.root, &["launch", "sibling", "--java", java], false)?;
    assert_eq!(
        fs::read(first.join("observed-client.txt"))?,
        fs::read(a.root.join("instances/sibling/game/observed-client.txt"))?
    );
    assert_eq!(fs::read_to_string(first.join("observed-jvm.txt"))?, "saved");
    // Same coordinate, different content. Both instances must continue using their own library.
    fs::write(tmp.join("variant.txt"), "second build")?;
    assert!(
        Command::new(bin.join("jar.exe"))
            .current_dir(tmp)
            .arg("uf")
            .arg(a.source.join(jar))
            .arg("variant.txt")
            .status()?
            .success()
    );
    a.install("conflict")?;
    run(
        &a.root,
        &[
            "launch",
            "conflict",
            "--java",
            java,
            "--jvm-arg=-Dfixture.conflict=true",
        ],
        false,
    )?;
    run(&a.root, &["launch", "sibling", "--java", java], false)?;
    assert!(!fs::read_to_string(first.join("observed-game.txt"))?.contains("two words"));
    assert!(pool.join("resourcepacks/Test.zip").is_file());
    let mut recipe = a.recipe.clone();
    recipe["loader"] = serde_json::json!("forge");
    recipe["fabric"] = serde_json::json!("47.4.0");
    recipe["packFiles"] =
        serde_json::json!([{"role":"mod","source":"early.jar","target":"mods/early.jar"}]);
    let profile = serde_json::json!({"id":"1.20.1-forge-47.4.0","inheritsFrom":"1.20.1",
        "mainClass":"net.fabricmc.loader.impl.launch.knot.EarlyClient","libraries":[{"name":"net.fabricmc:fabric-loader:0.16.9"}]});
    fs::write(a.source.join("fabric.json"), serde_json::to_vec(&profile)?)?;
    fs::write(&a.manifest, serde_json::to_vec(&recipe)?)?;
    super::fixture::pack_zip(
        &a.source.join("early.jar"),
        "META-INF/mods.toml",
        &serde_json::json!({}),
        &[("META-INF/services/net.minecraftforge.fixture", b"provider")],
    )?;
    a.install("early")?;
    let early = a.root.join("instances/early");
    let visible = early.join("game/mods/early.jar");
    assert!(!visible.exists());
    assert!(
        run(
            &a.root,
            &[
                "launch",
                "early",
                "--java",
                java,
                "--jvm-arg=-Dfixture.fail=true"
            ],
            false
        )
        .is_err()
    );
    assert!(!visible.exists() && !early.join("early-mods-run.json").exists());
    // Simulate interruption after projection. The next client still gets exactly one original JAR.
    fs::copy(
        early.join("shared-mods.json"),
        early.join("early-mods-run.json"),
    )?;
    fs::copy(a.source.join("early.jar"), &visible)?;
    run(
        &a.root,
        &[
            "launch",
            "early",
            "--java",
            java,
            "--jvm-arg=-Dfixture.edit=true",
        ],
        false,
    )?;
    assert_eq!(fs::read(&visible)?, b"private edit");
    recipe["fabric"] = serde_json::json!("47.4.1");
    let mut unverified = profile;
    unverified["id"] = serde_json::json!("1.20.1-forge-47.4.1");
    fs::write(
        a.source.join("fabric.json"),
        serde_json::to_vec(&unverified)?,
    )?;
    fs::write(&a.manifest, serde_json::to_vec(&recipe)?)?;
    super::fixture::pack_zip(
        &a.source.join("early.jar"),
        "META-INF/mods.toml",
        &serde_json::json!({}),
        &[],
    )?;
    a.install("unverified")?;
    let folder = a.root.join("instances/unverified");
    let jar = folder.join("game/mods/early.jar");
    assert!(folder.join("shared-mods.json").is_file() && !jar.exists());
    run(&a.root, &["launch", "unverified", "--java", java], false)?;
    assert!(!jar.exists() && !folder.join("early-mods-run.json").exists());
    chulch::private_mods(&a.root, "unverified")?;
    assert_eq!(fs::read(&jar)?, fs::read(a.source.join("early.jar"))?);
    assert!(chulch::maintenance::verify(&a.root)?.issues.is_empty());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "set CHULCH_TEST_JAVA to a Windows x64 Java 17 executable"]
fn failed_java_releases_run_lock_and_leaves_worlds_in_place() -> Result<()> {
    let f = Fixture::new()?;
    f.install("alpha")?;
    let java = PathBuf::from(std::env::var_os("CHULCH_TEST_JAVA").expect("CHULCH_TEST_JAVA"));
    let player = chulch::Player {
        name: "Player".into(),
        uuid: "00000000-0000-4000-8000-000000000001".into(),
    };
    let launch = |world| chulch::launch(&f.root, "alpha", &java, &player, world);
    let instance = f.root.join("instances/alpha");
    let held = fs::File::create(instance.join("run.lock"))?;
    held.lock()?;
    assert!(launch(None).unwrap_err().to_string().contains("busy"));
    drop(held);
    assert!(launch(Some("../other")).is_err());
    assert!(
        launch(Some("Missing"))
            .unwrap_err()
            .to_string()
            .contains("no saved world")
    );
    write(
        &instance,
        "game/saves/Test World/level.dat",
        b"private save",
    )?;
    // The fixture JAR has no main class, so the real JVM exits unsuccessfully.
    for _ in 0..2 {
        assert!(!launch(Some("Test World"))?.success());
        assert_eq!(fs::read_dir(f.root.join("work"))?.count(), 0);
        assert_eq!(
            fs::read(instance.join("game/saves/Test World/level.dat"))?,
            b"private save"
        );
    }
    Ok(())
}
