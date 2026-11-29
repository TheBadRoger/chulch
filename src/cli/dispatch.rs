use super::{
    AccountAction, ArgumentAction, CacheAction, Cli, Command, Instance, LaunchOptions, ListOptions,
    Resources, Workspace, completion, import_console,
};
use anyhow::{Context, Result};
use chulch::{settings::AccountMode, workspace};
use clap::Parser;
use std::path::Path;

fn launch(root: &Path, id: &str, world: Option<&str>, options: LaunchOptions) -> Result<i32> {
    let player;
    let session;
    let account = chulch::settings::load()?.account;
    let identity = match options.account.unwrap_or(account.active) {
        AccountMode::Offline => {
            player = chulch::Player {
                name: options.player.unwrap_or(account.offline_name),
                uuid: options.uuid.unwrap_or(account.offline_uuid),
            };
            chulch::LaunchIdentity::Offline(&player)
        }
        AccountMode::Microsoft => {
            anyhow::ensure!(
                options.player.is_none() && options.uuid.is_none(),
                "--player and --uuid only apply to offline accounts"
            );
            session = chulch::account::session()?;
            chulch::LaunchIdentity::Microsoft(&session)
        }
    };
    let extra = chulch::LaunchArguments {
        jvm: options.extra.jvm_arg,
        game: options.extra.game_args,
    };
    let status =
        chulch::launch_with_identity(root, id, options.java.as_deref(), identity, world, &extra)?;
    eprintln!("Java: {status}");
    Ok(status.code().unwrap_or(1))
}

fn display_bytes(bytes: u64) -> String {
    for (unit, step) in [("GiB", 1 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
        if bytes >= step {
            return format!("{:.2} {unit}", bytes as f64 / step as f64);
        }
    }
    format!("{bytes} B")
}

fn list(root: &Path, options: ListOptions) -> Result<()> {
    if !options.long {
        for id in chulch::list(root)? {
            println!("{id}");
        }
        return Ok(());
    }
    let mut rows = vec![
        [
            "INSTANCE",
            "MINECRAFT",
            "LOADER",
            "JAVA",
            "MODS",
            "WORLDS",
            "LAYER SIZE",
            "CONTENT SIZE",
        ]
        .map(String::from),
    ];
    for usage in chulch::maintenance::list_sizes(root)? {
        let info = usage.info;
        let version = if info.loader == chulch::Loader::Vanilla {
            &info.minecraft
        } else {
            &info.loader_version
        };
        let loader = format!("{}-{version}", info.loader.name());
        rows.push([
            info.id,
            info.minecraft,
            loader,
            info.java_major.to_string(),
            usage.mod_count.to_string(),
            info.worlds.len().to_string(),
            display_bytes(usage.layer_bytes),
            display_bytes(usage.content_bytes),
        ]);
    }
    let widths: [usize; 8] =
        std::array::from_fn(|i| rows.iter().map(|row| row[i].len()).max().unwrap_or(0));
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            if index == row.len() - 1 {
                println!("{cell}");
            } else {
                print!("{cell:<width$}  ", width = widths[index]);
            }
        }
    }
    Ok(())
}

pub(crate) fn run() -> Result<i32> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Account { action } => {
            match action {
                AccountAction::Login { client_id } => {
                    let configured = chulch::settings::load()?.account.client_id;
                    let id = client_id
                        .clone()
                        .or(configured)
                        .context("Set account.client_id or pass --client-id to sign in")?;
                    println!("Signed in as {}", chulch::account::login(&id)?);
                }
                AccountAction::Status => match chulch::account::status()? {
                    Some((name, uuid)) => println!("Saved Minecraft profile: {name} ({uuid})"),
                    None => println!("No Microsoft account saved."),
                },
                AccountAction::Logout => {
                    chulch::account::logout()?;
                    println!("Local Microsoft sign-in data removed.");
                }
            }
            return Ok(0);
        }
        Command::Config => {
            println!("Saved {}", chulch::settings::edit()?.display());
            return Ok(0);
        }
        Command::Completions { shell } => return completion::script(*shell).map(|()| 0),
        Command::Complete => return completion::powershell().map(|()| 0),
        _ => {}
    }
    if let Command::Workspace {
        action: Some(Workspace::Use { path }),
    } = &cli.command
    {
        println!("{}", workspace::set_default(path)?.display());
        return Ok(0);
    }
    let root = workspace::resolve(cli.workspace)?;
    let current = |id: Option<String>| id.map(Ok).unwrap_or_else(|| workspace::selected(&root));
    match cli.command {
        Command::Cache { action } => match action {
            CacheAction::Index => println!(
                "Indexed {} new CurseForge files.",
                chulch::curse_cache::index_installed(&root)?
            ),
        },
        Command::Completions { .. }
        | Command::Complete
        | Command::Account { .. }
        | Command::Config => unreachable!(),
        Command::Import { minecraft } => import_console::run(&root, &minecraft)?,
        Command::Resources { action } => match action.unwrap_or(Resources::Show) {
            Resources::Use { path } => {
                println!("{}", chulch::resources::set(&root, &path)?.display())
            }
            Resources::Show => match chulch::resources::current()? {
                Some(path) => println!("{}", path.display()),
                None => println!("No shared resource directory configured."),
            },
            Resources::Clear => {
                chulch::resources::clear()?;
                println!("Disconnected the shared resource directory.");
            }
        },
        Command::Workspace {
            action: Some(Workspace::Migrate),
        } => {
            println!(
                "Migrated or verified {} instances.",
                chulch::migrate_workspace(&root)?
            );
        }
        Command::Workspace { .. } => println!("{}", root.display()),
        Command::Verify { json } => {
            let report = chulch::maintenance::verify(&root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "{} instances, {} referenced objects checked, {} issues",
                    report.instances,
                    report.checked_objects,
                    report.issues.len()
                );
                for issue in &report.issues {
                    println!(
                        "[{}] {}: {}",
                        issue.instances.join(", "),
                        issue.file,
                        issue.reason
                    );
                }
            }
            return Ok(i32::from(!report.issues.is_empty()));
        }
        Command::Usage { json } => {
            let usage = chulch::maintenance::usage(&root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&usage)?);
            } else {
                let size =
                    |bytes: u64| format!("{:.2} MiB ({bytes} bytes)", bytes as f64 / 1_048_576.0);
                println!("Object store: {}", size(usage.store_bytes));
                println!("Manual CurseForge files: {}", size(usage.manual_bytes));
                println!("Other pack files: {}", size(usage.pack_bytes));
                println!("Uninstall backups: {}", size(usage.backup_bytes));
                println!("Other workspace files: {}", size(usage.other_bytes));
                println!("Workspace total: {}", size(usage.workspace_bytes));
                println!(
                    "Objects referenced by installed instances: {}",
                    size(usage.referenced_bytes)
                );
                println!(
                    "Saved by sharing across instances: {}",
                    size(usage.saved_bytes)
                );
                for (id, bytes) in usage.private_bytes_by_instance {
                    println!("Private game files [{id}]: {}", size(bytes));
                }
                println!(
                    "Temporary runtime copies: {}",
                    size(usage.runtime_copy_bytes)
                );
            }
        }
        Command::Use { id } => {
            workspace::select(&root, &id)?;
            println!("{id}");
        }
        Command::List(options)
        | Command::Instance {
            action: Instance::List(options),
        } => list(&root, options)?,
        Command::Instance {
            action: Instance::ShareMods { id, dry_run },
        } => {
            let (count, bytes) = chulch::share_mods(&root, &current(id)?, dry_run)?;
            let label = if dry_run { "Eligible" } else { "Shared" };
            println!("{label}: {count} mod JARs, {bytes} bytes");
        }
        Command::Instance {
            action: Instance::PrivateMods { id },
        } => {
            chulch::private_mods(&root, &current(id)?)?;
            println!("Restored private mod JARs.");
        }
        Command::Instance {
            action: Instance::Config { id },
        } => {
            let path = chulch::config::edit(&root, &current(id)?)?;
            println!("Saved {}", path.display());
        }
        Command::Args { action } => match action {
            ArgumentAction::Clear { id } => {
                let id = current(id)?;
                chulch::set_saved_args(&root, &id, Some(vec![]), Some(vec![]))?;
                println!("Cleared launch arguments for {id}");
            }
        },
        Command::Info { id, json } => {
            let info = chulch::info(&root, &current(id)?)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                println!(
                    "{}\nMinecraft {}\n{} Loader {}\nJava {} ({})\nGame directory: {}\nWorlds: {}",
                    info.id,
                    info.minecraft,
                    info.loader.name(),
                    info.loader_version,
                    info.java_major,
                    info.platform,
                    info.game.display(),
                    info.worlds.join(", ")
                );
            }
        }
        Command::Java { id, install } => {
            let j = chulch::instance_java(&root, &current(id)?, install)?;
            println!("{}  {}", j.version, j.executable.display());
        }
        Command::Launch { id, world, options } => {
            return launch(&root, &current(id)?, world.as_deref(), options);
        }
        Command::Quick {
            id_or_world,
            world,
            options,
        } => {
            let (id, save) = match world {
                Some(w) => (id_or_world, w),
                None => (current(None)?, id_or_world),
            };
            return launch(&root, &id, Some(&save), options);
        }
        Command::Uninstall { id, delete_data } => {
            let id = current(id)?;
            match chulch::uninstall(&root, &id, delete_data)? {
                Some(saved) => println!("Uninstalled {id}. Data retained in {}", saved.display()),
                None => println!("Uninstalled {id} and deleted its private data."),
            }
        }
        Command::Instance {
            action:
                Instance::Import {
                    id,
                    manifest,
                    source,
                },
        } => {
            chulch::import(&root, &id, &manifest, &source)?;
            println!("Installed {id}");
        }
        Command::Install {
            pack,
            id,
            source,
            manual,
            optional,
            offline,
        } => {
            let id = id.unwrap_or_else(|| {
                pack.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "-")
            });
            let source = source.or(chulch::settings::load()?.source);
            if pack
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                chulch::import(
                    &root,
                    &id,
                    &pack,
                    source.as_deref().context(
                        "a local recipe requires --source or the launcher source setting",
                    )?,
                )?;
            } else {
                chulch::install_pack_with_options(
                    &root,
                    &id,
                    &pack,
                    source.as_deref(),
                    manual.as_deref(),
                    optional,
                    offline,
                )?;
            }
            println!("Installed {id}");
        }
    }
    Ok(0)
}
