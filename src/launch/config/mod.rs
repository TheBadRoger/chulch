use crate::{instances::generation, instances::instance, storage::lock, storage::paths::under};
pub(crate) mod options;
pub(crate) mod words;
use anyhow::{Context, Result, bail, ensure};
use options::Settings;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn open_editor(path: &Path, configured: Option<&str>) -> Result<()> {
    if let Some(value) = configured {
        let mut command = if Path::new(&value).is_file() {
            Command::new(value)
        } else {
            let words = words::split(value).context("Invalid editor command")?;
            let (program, args) = words.split_first().context("Empty editor command")?;
            let mut command = Command::new(program);
            command.args(args);
            command
        };
        let status = command
            .arg(path)
            .status()
            .context("Could not start the configured editor")?;
        ensure!(status.success(), "Editor exited with {status}");
        return Ok(());
    }

    let fallback = if cfg!(windows) { "notepad.exe" } else { "vi" };
    for program in ["vim", "nano", fallback] {
        match Command::new(program).arg(path).status() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            result => {
                let status = result.with_context(|| format!("Could not start {program}"))?;
                ensure!(status.success(), "{program} exited with {status}");
                return Ok(());
            }
        }
    }
    bail!("No text editor found. Set editor in launcher.toml to an installed editor.")
}

pub(crate) fn contents(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Read {}", path.display())),
    }
}

const FILE_NAME: &str = "launch-args.toml";

#[derive(PartialEq)]
enum Source {
    Toml(Vec<u8>),
    Legacy(Vec<u8>),
    Empty,
}

impl Source {
    fn load(dir: &Path) -> Result<Self> {
        if let Some(bytes) = contents(&under(dir, FILE_NAME)?)? {
            return Ok(Self::Toml(bytes));
        }
        Ok(contents(&under(dir, "launch-args.json")?)?.map_or(Self::Empty, Self::Legacy))
    }

    fn settings(&self) -> Result<Settings> {
        let settings = match self {
            Self::Toml(bytes) => {
                let table = toml_table(bytes)?;
                if flat(&table) {
                    ensure!(
                        table
                            .keys()
                            .all(|key| matches!(key.as_str(), "jvm" | "game")),
                        "Unknown field in legacy launch configuration"
                    );
                    Settings::from_extra(table.try_into()?)
                } else {
                    table.try_into()?
                }
            }
            Self::Legacy(bytes) => Settings::from_extra(
                serde_json::from_slice(bytes).context("Invalid legacy launch-args.json")?,
            ),
            Self::Empty => Settings::default(),
        };
        settings.validate()?;
        Ok(settings)
    }
}

pub(crate) fn toml_table(bytes: &[u8]) -> Result<toml::Table> {
    Ok(toml::from_str(
        std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}'),
    )?)
}

// Keep comments (including disabled settings) when upgrading ordinary editor templates.
// For less common TOML spellings, fall back to serializing the validated target table.
pub(crate) fn migrated_text(bytes: &[u8], expected: &toml::Table) -> Result<String> {
    #[derive(serde::Deserialize)]
    struct OldExtra {
        extra: toml::Spanned<Vec<String>>,
    }

    let original = toml_table(bytes)?;
    let nested = original
        .get("game-default")
        .is_some_and(|g| g.get("jvm").is_some() || g.get("game").is_some());
    let mut out = String::new();
    let mut account_section = false;
    for line in std::str::from_utf8(bytes)?.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            account_section = trimmed.split('#').next().unwrap_or("").trim() == "[account]";
        }
        if account_section
            && trimmed
                .split_once('=')
                .is_some_and(|(key, _)| key.trim_end() == "client_id")
        {
            continue;
        }
        if trimmed.starts_with("[game-default.jvm]") {
            out.push_str(&line.replacen("[game-default.jvm]", "[jvm-default]", 1));
        } else if trimmed.starts_with("[game-default.game]") {
            out.push_str(&line.replacen("[game-default.game]", "[game-default]", 1));
        } else if nested && trimmed.starts_with("[game-default]") {
            out.push_str(&line.replacen("[game-default]", "", 1));
        } else if trimmed.starts_with("extra")
            && let Ok(old) = toml::from_str::<OldExtra>(line)
        {
            let mut edited = line.to_owned();
            let value = toml::Value::String(words::join(old.extra.get_ref())).to_string();
            edited.replace_range(old.extra.span(), &value);
            out.push_str(&edited);
        } else {
            out.push_str(line);
        }
    }
    if toml_table(out.as_bytes()).ok().as_ref() == Some(expected) {
        Ok(out)
    } else {
        Ok(toml::to_string_pretty(expected)?)
    }
}

fn flat(table: &toml::Table) -> bool {
    ["jvm", "game"]
        .iter()
        .any(|key| table.get(*key).is_some_and(toml::Value::is_array))
}

pub(crate) fn read_settings(dir: &Path) -> Result<Settings> {
    Source::load(dir)?
        .settings()
        .with_context(|| format!("Read launch configuration in {}", dir.display()))
}

pub(crate) fn replace_groups(
    dir: &Path,
    jvm: Option<Vec<String>>,
    game: Option<Vec<String>>,
) -> Result<()> {
    let mut settings = read_settings(dir)?;
    if let Some(extra) = jvm {
        let java = settings.jvm.java.take();
        settings.jvm = options::Jvm::default();
        settings.jvm.java = java;
        settings.jvm.extra = extra;
    }
    if let Some(extra) = game {
        settings.game = options::Game::default();
        settings.game.extra = extra;
    }
    settings.validate()?;
    let path = under(dir, FILE_NAME)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(settings.template()?.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// Edit a draft so a failed edit leaves the live config intact.
pub fn edit(root: &Path, id: &str) -> Result<PathBuf> {
    let lock_path = under(root, "instances.lock")?;
    let global = lock(&lock_path, true)?;
    let dir = instance(root, id)?;
    generation(root, &dir)?;
    let before = Source::load(&dir)?;
    let profile = fs::read(under(&dir, "profile.json")?)?;
    drop(global);

    let draft = tempfile::Builder::new()
        .prefix("launch-args-")
        .suffix(".toml")
        .tempfile_in(under(root, "work")?)?
        .into_temp_path();
    match &before {
        Source::Toml(bytes) => {
            let migrated = if let Ok(mut table) = toml_table(bytes) {
                if flat(&table) {
                    before
                        .settings()
                        .ok()
                        .map(|settings| settings.template())
                        .transpose()?
                } else if options::migrate_extra(&mut table, &["jvm", "game"]).unwrap_or(false) {
                    Some(migrated_text(bytes, &table)?)
                } else {
                    None
                }
            } else {
                None
            };
            fs::write(
                &draft,
                migrated.as_deref().map(str::as_bytes).unwrap_or(bytes),
            )?;
        }
        _ => fs::write(&draft, before.settings()?.template()?)?,
    }
    open_editor(&draft, crate::settings::load()?.editor.as_deref())?;

    crate::storage::paths::no_link(&draft)?;
    let validate = || -> Result<()> {
        let bytes = fs::read(&draft)?;
        let mut table = toml_table(&bytes)?;
        if options::migrate_extra(&mut table, &["jvm", "game"])? {
            fs::write(&draft, migrated_text(&bytes, &table)?)?;
        }
        let settings: Settings = table.try_into()?;
        settings.validate()
    };
    validate().context("Invalid launch configuration (TOML)")?;

    let _global = lock(&lock_path, true)?;
    let dir = instance(root, id)?;
    let path = under(&dir, FILE_NAME)?;
    ensure!(
        fs::read(under(&dir, "profile.json")?)? == profile && Source::load(&dir)? == before,
        "The instance or its configuration changed while editing. Run chulch instance config again."
    );
    fs::File::options().write(true).open(&draft)?.sync_all()?;
    draft.persist(&path)?;
    Ok(path)
}
