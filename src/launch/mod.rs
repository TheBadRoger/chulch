pub mod config;
pub mod java;
mod memory;
mod natives;

use crate::{
    LaunchArguments,
    instances::{generation, install::materialize, instance},
    packs::metadata::{self, Layer, Role},
    storage::{lock, paths::under, store},
};
use anyhow::{Context, Result, ensure};
use config::read_settings;
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

pub struct Player {
    pub name: String,
    pub uuid: String,
}

pub enum LaunchIdentity<'a> {
    Offline(&'a Player),
    Microsoft(&'a crate::account::Session),
}

pub(crate) fn valid_player_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub(crate) const fn valid_uuid(uuid: &str) -> bool {
    let bytes = uuid.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let valid = match i {
            8 | 13 | 18 | 23 => bytes[i] == b'-',
            _ => bytes[i].is_ascii_hexdigit(),
        };
        if !valid {
            return false;
        }
        i += 1;
    }
    true
}

pub fn launch(
    root: &Path,
    id: &str,
    java: &Path,
    player: &Player,
    world: Option<&str>,
) -> Result<ExitStatus> {
    launch_with_java(root, id, Some(java), player, world)
}

pub fn launch_with_java(
    root: &Path,
    id: &str,
    java: Option<&Path>,
    player: &Player,
    world: Option<&str>,
) -> Result<ExitStatus> {
    launch_with_args(root, id, java, player, world, &LaunchArguments::default())
}

pub fn saved_args(root: &Path, id: &str) -> Result<LaunchArguments> {
    let dir = instance(root, id)?;
    generation(root, &dir)?;
    Ok(read_settings(&dir)?.resolve(LaunchArguments::default(), &LaunchArguments::default()))
}

/// Replace the specified groups, preserving the other group's most recent value.
pub fn set_saved_args(
    root: &Path,
    id: &str,
    jvm: Option<Vec<String>>,
    game: Option<Vec<String>>,
) -> Result<()> {
    let _global = lock(&under(root, "instances.lock")?, true)?;
    let dir = instance(root, id)?;
    generation(root, &dir)?;
    crate::config::replace_groups(&dir, jvm, game)
}

pub fn instance_java(root: &Path, id: &str, install: bool) -> Result<java::Java> {
    let dir = instance(root, id)?;
    let major = generation(root, &dir)?.java_major;
    java::select(
        root,
        major,
        read_settings(&dir)?.jvm.java.as_deref(),
        install,
    )
}

pub fn launch_with_args(
    root: &Path,
    id: &str,
    java: Option<&Path>,
    player: &Player,
    world: Option<&str>,
    extra: &LaunchArguments,
) -> Result<ExitStatus> {
    launch_with_identity(
        root,
        id,
        java,
        LaunchIdentity::Offline(player),
        world,
        extra,
    )
}

pub fn launch_with_identity(
    root: &Path,
    id: &str,
    java: Option<&Path>,
    identity: LaunchIdentity<'_>,
    world: Option<&str>,
    extra: &LaunchArguments,
) -> Result<ExitStatus> {
    launch_prepared(
        prepare_launch(root, id, world)?,
        java,
        identity,
        extra,
        false,
    )
}

pub struct PreparedLaunch<'a> {
    root: PathBuf,
    instance: PathBuf,
    game: PathBuf,
    world: Option<&'a str>,
    generation: crate::instances::model::Generation,
    defaults: config::options::Settings,
    _running: fs::File,
}

pub fn prepare_launch<'a>(
    root: &Path,
    id: &str,
    world: Option<&'a str>,
) -> Result<PreparedLaunch<'a>> {
    let root = std::path::absolute(root)?;
    let instance = instance(&root, id)?;
    let global = lock(&under(&root, "instances.lock")?, true)?;
    ensure!(instance.is_dir(), "no installed instance named {id:?}");
    let _running = lock(&under(&instance, "run.lock")?, false)?;
    let mut defaults = read_settings(&instance)?;
    defaults.inherit(crate::settings::load()?.launch_defaults())?;
    drop(global);
    let gen_info = generation(&root, &instance)?;
    let supported = match gen_info.argument_profile.as_str() {
        "modern-v1" => true,
        "fabric-offline-1.20.1-v1" | "fabric-modern-v1" => {
            gen_info.main_class == metadata::FABRIC_MAIN
        }
        _ => false,
    };
    ensure!(
        supported && gen_info.platform == "windows-x64" && gen_info.layers.len() == 3,
        "unsupported launch profile"
    );
    let game = under(&instance, "game")?;
    if let Some(name) = world {
        ensure!(
            gen_info
                .quick_play
                .unwrap_or(gen_info.minecraft == "1.20.1"),
            "this Minecraft version does not declare singleplayer Quick Play support"
        );
        crate::storage::paths::component(name)?;
        ensure!(
            under(&game, &format!("saves/{name}/level.dat"))?.is_file(),
            "no saved world named {name:?} in {id}"
        );
    }
    under(&game, "mods")?;
    Ok(PreparedLaunch {
        root,
        instance,
        game,
        world,
        generation: gen_info,
        defaults,
        _running,
    })
}

pub fn launch_prepared(
    target: PreparedLaunch<'_>,
    java: Option<&Path>,
    identity: LaunchIdentity<'_>,
    extra: &LaunchArguments,
    allow_low_memory: bool,
) -> Result<ExitStatus> {
    let PreparedLaunch {
        root,
        instance,
        game,
        world,
        generation: gen_info,
        defaults,
        _running,
    } = target;
    let player = match identity {
        LaunchIdentity::Offline(p) => p,
        LaunchIdentity::Microsoft(s) => &s.player,
    };
    ensure!(
        valid_player_name(&player.name),
        "invalid Minecraft player name"
    );
    ensure!(
        valid_uuid(&player.uuid),
        "expected a hyphenated player UUID"
    );
    let java = crate::java::select(
        &root,
        gen_info.java_major,
        java.or(defaults.jvm.java.as_deref()),
        true,
    )?;
    eprintln!("Java {} ({})", java.version, java.executable.display());
    let view = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(under(&root, "work")?)?;
    let natives = view.path().join("natives");
    fs::create_dir(&natives)?;
    let mut classpath = vec![];
    let client_name = format!("{}.jar", gen_info.minecraft);
    let client_target = format!("client/{client_name}");
    let mut inherited = BTreeSet::new();
    let store_lock = lock(&under(&root, "store.lock")?, true)?;
    let game_layer: Layer = store::record(&root, "layers", &gen_info.layers[0])?;
    let index_hash = crate::storage::assets::prepare(&root, &game_layer, &gen_info.asset_index)?;
    let mut discovery = LaunchArguments::default();
    let mut _bridge = None;
    let mut runtime_entries = Vec::new();
    let mut log_config = None;
    // An inherited Maven library is replaced by group, artifact and classifier.
    for idx in [1, 0, 2] {
        let layer: Layer = store::record(&root, "layers", &gen_info.layers[idx])?;
        if idx == 2 {
            _bridge = crate::instances::shared_mods::discovery(
                &root,
                &instance,
                view.path(),
                &gen_info,
                &layer,
                &mut discovery,
            )?;
        }
        for entry in layer.entries {
            if gen_info.argument_profile == "modern-v1"
                && matches!(entry.role, Role::Classpath | Role::Native { .. })
                && let Some((artifact, classifier)) = dependency_key(&entry.target)
            {
                let key = (artifact.to_owned(), classifier.to_owned());
                if idx == 1 {
                    inherited.insert(key);
                } else if idx == 0 && inherited.contains(&key) {
                    continue;
                }
            }
            match entry.role {
                Role::LogConfig => {
                    ensure!(
                        idx == 0 && log_config.is_none(),
                        "unexpected client logging configuration"
                    );
                    log_config = Some(materialize(&root, view.path(), &entry)?);
                }
                Role::Native { ref exclude } => {
                    ensure!(idx < 2, "native library outside runtime layers");
                    store::copy_checked(&root, &entry.blob, std::io::sink())?;
                    let jar = fs::File::open(store::path(&root, &entry.blob)?)?;
                    natives::extract(jar, &natives, exclude)?;
                }
                Role::Asset => ensure!(idx == 0, "unexpected asset outside game layer"),
                Role::Library | Role::Classpath => {
                    runtime_entries.push((idx, entry));
                }
                Role::Mod | Role::Template => {
                    under(&instance, &entry.target)?;
                }
            }
        }
    }
    let shared_libraries = under(&root, "store/libraries")?;
    let mut share_layout = true;
    let mut targets = BTreeSet::new();
    for (_, entry) in &runtime_entries {
        if let Some(relative) = entry.target.strip_prefix("libraries/") {
            ensure!(
                targets.insert(relative.to_uppercase()),
                "duplicate runtime library: {relative}"
            );
            let dest = under(&shared_libraries, relative)?;
            if dest.try_exists()? && store::fingerprint(&dest)? != entry.blob {
                share_layout = false;
            }
        }
    }
    let libraries = if share_layout {
        shared_libraries
    } else {
        view.path().join("libraries")
    };
    #[cfg(windows)]
    let mut library_handles = Vec::new();
    for (idx, entry) in runtime_entries {
        let path = if idx == 0 && entry.role == Role::Classpath && entry.target == client_target {
            store::copy_checked(&root, &entry.blob, std::io::sink())?;
            store::promote_jar(&root, &entry.blob, &client_name)?;
            let shared = store::path(&root, &entry.blob)?;
            // Some loaders match the client by filename in their ignore list.
            if shared.file_name() == Some(client_name.as_ref()) {
                shared
            } else {
                materialize(&root, view.path(), &entry)?
            }
        } else if share_layout && let Some(relative) = entry.target.strip_prefix("libraries/") {
            store::publish_library(&root, relative, &entry.blob)?;
            let shared = under(&libraries, relative)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                // The runtime may read these Maven paths, but cannot overwrite another instance's library.
                library_handles.push(fs::File::options().read(true).share_mode(1).open(&shared)?);
            }
            shared
        } else {
            materialize(&root, view.path(), &entry)?
        };
        if entry.role == Role::Classpath {
            classpath.push(path);
        }
    }
    drop(store_lock);
    let mut command = Command::new(java.executable);
    command.current_dir(&game);
    let assets = under(&root, "store/assets")?;
    let classpath = env::join_paths(classpath)?;
    let expand = |mut input: &str| -> Result<String> {
        let mut output = String::new();
        while let Some((prefix, rest)) = input.split_once("${") {
            let (key, tail) = rest
                .split_once('}')
                .context("unclosed launch placeholder")?;
            output.push_str(prefix);
            let value = match key {
                "library_directory" => libraries.to_str(),
                "log_config" => log_config.as_deref().and_then(Path::to_str),
                "classpath_separator" => Some(if cfg!(windows) { ";" } else { ":" }),
                "classpath" => classpath.to_str(),
                "version_name" => Some(gen_info.minecraft.as_str()),
                "game_directory" => game.to_str(),
                "assets_root" => assets.to_str(),
                "natives_directory" => natives.to_str(),
                "assets_index_name" => Some(index_hash.as_str()),
                "auth_player_name" => Some(player.name.as_str()),
                "auth_uuid" => Some(player.uuid.as_str()),
                "auth_access_token" => Some("0"),
                "clientid" | "auth_xuid" => Some(""),
                "user_type" => Some("legacy"),
                "user_properties" => Some("{}"),
                "version_type" => Some("release"),
                "launcher_name" => Some("chulch"),
                "launcher_version" => Some(env!("CARGO_PKG_VERSION")),
                _ => anyhow::bail!("unsupported launch placeholder {key}"),
            };
            output.push_str(value.context("invalid Unicode in launch path")?);
            input = tail;
        }
        output.push_str(input);
        Ok(output)
    };
    let args = if gen_info.argument_profile == "modern-v1" {
        gen_info.arguments
    } else {
        crate::packs::loader::Arguments::offline_defaults()
    };
    let expanded = |args: Vec<String>| args.iter().map(|s| expand(s)).collect::<Result<Vec<_>>>();
    let mut base = LaunchArguments {
        jvm: expanded(args.jvm)?,
        game: expanded(args.game)?,
    };
    base.jvm.insert(0, "-Xmx2G".into());
    if let Some(name) = world {
        base.game
            .extend(["--quickPlaySingleplayer".into(), name.into()]);
    }
    let mut args = defaults.resolve(base, extra);
    args.jvm.extend(discovery.jvm);
    args.game.extend(discovery.game);
    let _heap = memory::admit(&root, view.path(), &args.jvm, allow_low_memory)?;
    if let LaunchIdentity::Microsoft(session) = identity {
        session.set_game_identity(&mut args.game);
    }
    command.args(args.jvm);
    let direct_packs = matches!(gen_info.minecraft.as_str(), "1.20.1" | "1.21.1");
    crate::resources::with_packs(&instance, view.path(), direct_packs, |discovery| {
        if let Some((agent, list)) = discovery {
            command
                .arg(format!("-javaagent:{}", agent.display()))
                .arg(format!("-Dchulch.resourcePackList={}", list.display()));
        }
        command.arg(&gen_info.main_class).args(args.game);
        command.status().context("start Minecraft client")
    })
}

fn dependency_key(target: &str) -> Option<(&str, &str)> {
    let path = target.strip_prefix("libraries/")?;
    let (parent, file) = path.rsplit_once('/')?;
    let (artifact_path, version) = parent.rsplit_once('/')?;
    let (_, artifact) = artifact_path.rsplit_once('/')?;
    let suffix = file
        .strip_prefix(artifact)?
        .strip_prefix('-')?
        .strip_prefix(version)?;
    Some((artifact_path, suffix))
}
