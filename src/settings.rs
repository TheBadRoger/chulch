use crate::{
    config::{
        contents, open_editor,
        options::{Game, Jvm, Settings},
        toml_table,
    },
    storage::{lock, paths::no_link},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    pub workspace: Option<PathBuf>,
    pub editor: Option<String>,
    pub source: Option<PathBuf>,
    pub(crate) java_homes: Vec<PathBuf>,
    pub(crate) trace_downloads: bool,
    pub(crate) curseforge_api_key: Option<String>,
    #[serde(rename = "game-default")]
    game_default: Game,
    #[serde(rename = "jvm-default")]
    jvm_default: Jvm,
    pub(crate) mirrors: Mirrors,
    pub account: Account,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum AccountMode {
    #[default]
    Offline,
    Microsoft,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Account {
    pub active: AccountMode,
    pub offline_name: String,
    pub offline_uuid: String,
    pub client_id: Option<String>,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            active: AccountMode::Offline,
            offline_name: "Player".into(),
            offline_uuid: "00000000-0000-4000-8000-000000000001".into(),
            client_id: None,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Mirrors {
    pub(crate) game: Vec<String>,
    pub(crate) mods: Vec<String>,
    pub(crate) java: Vec<String>,
}

impl Default for Mirrors {
    fn default() -> Self {
        let sources = |base: &str| vec![base.to_owned(), "official".into()];
        Self {
            game: sources("https://bmclapi2.bangbang93.com"),
            mods: sources("https://mod.mcimirror.top"),
            java: sources("https://mirrors.tuna.tsinghua.edu.cn/Adoptium"),
        }
    }
}

impl Launcher {
    pub(crate) fn launch_defaults(self) -> Settings {
        Settings {
            jvm: self.jvm_default,
            game: self.game_default,
        }
    }
}

// Keep old files readable and offer the new layout the next time the user edits them.
fn migrate(table: &mut toml::Table) -> Result<bool> {
    let mut changed = false;
    if let Some(group) = table
        .get_mut("game-default")
        .and_then(toml::Value::as_table_mut)
    {
        let jvm = group.remove("jvm");
        if let Some(game) = group.remove("game") {
            ensure!(group.is_empty(), "Conflicting old and new game defaults");
            *group = game
                .as_table()
                .context("Expected a game defaults table")?
                .clone();
            changed = true;
        }
        if let Some(jvm) = jvm {
            ensure!(
                !table.contains_key("jvm-default"),
                "Conflicting old and new JVM defaults"
            );
            table.insert("jvm-default".into(), jvm);
            changed = true;
        }
    }
    changed |= crate::config::options::migrate_extra(table, &["game-default", "jvm-default"])?;
    Ok(changed)
}

fn parse(bytes: &[u8]) -> Result<Launcher> {
    let mut table = toml_table(bytes)?;
    migrate(&mut table)?;
    let mut launcher: Launcher = table.try_into()?;
    ensure!(
        launcher.jvm_default.java.is_none(),
        "Set jvm.java in the instance configuration"
    );
    for path in launcher
        .workspace
        .iter()
        .chain(&launcher.source)
        .chain(&launcher.java_homes)
    {
        ensure!(
            path.is_absolute(),
            "workspace, source and java_homes require absolute paths"
        );
    }
    if let Some(editor) = &launcher.editor {
        ensure!(!editor.trim().is_empty(), "editor cannot be empty");
    }
    Settings::validate_groups(&launcher.jvm_default, &launcher.game_default)?;
    let account = &launcher.account;
    ensure!(
        crate::launch::valid_player_name(&account.offline_name),
        "Invalid offline player name"
    );
    ensure!(
        crate::launch::valid_uuid(&account.offline_uuid),
        "Invalid offline UUID"
    );
    if let Some(id) = &account.client_id {
        ensure!(
            crate::launch::valid_uuid(id),
            "Invalid application client ID"
        );
    }
    for group in [
        &mut launcher.mirrors.game,
        &mut launcher.mirrors.mods,
        &mut launcher.mirrors.java,
    ] {
        for source in group.iter_mut().filter(|s| s.as_str() != "official") {
            let uri: ureq::http::Uri = source.parse().context("Invalid mirror URL")?;
            ensure!(
                uri.scheme_str() == Some("https")
                    && uri.host().is_some_and(|h| !h.is_empty())
                    && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
                    && !source.contains(['?', '#']),
                "Mirror must be an HTTPS base URL or 'official'"
            );
            source.truncate(source.trim_end_matches('/').len());
        }
        if !group.iter().any(|s| s == "official") {
            group.push("official".into());
        }
    }
    Ok(launcher)
}

pub fn load() -> Result<Launcher> {
    if env::var_os("APPDATA").is_none() {
        return Ok(Launcher::default());
    }
    let path = crate::workspace::config_dir()?.join("launcher.toml");
    match contents(&path)? {
        Some(bytes) => parse(&bytes).with_context(|| format!("Read {}", path.display())),
        None => Ok(Launcher::default()),
    }
}

pub fn edit() -> Result<PathBuf> {
    let dir = crate::workspace::config_dir()?;
    fs::create_dir_all(&dir)?;
    let path = dir.join("launcher.toml");
    let before = contents(&path)?;
    let draft = tempfile::Builder::new()
        .prefix("launcher-")
        .suffix(".toml")
        .tempfile_in(&dir)?
        .into_temp_path();
    let mut table = before
        .as_deref()
        .and_then(|b| toml_table(b).ok())
        .unwrap_or_default();
    let editor = table
        .get("editor")
        .and_then(toml::Value::as_str)
        .map(String::from);
    let initial = match &before {
        None => template()?.into_bytes(),
        Some(bytes) if migrate(&mut table).unwrap_or(false) => {
            crate::config::migrated_text(bytes, &table)?.into_bytes()
        }
        Some(bytes) => bytes.clone(),
    };
    fs::write(&draft, initial)?;
    open_editor(&draft, editor.as_deref())?;
    no_link(&draft)?;
    let edited = fs::read(&draft)?;
    parse(&edited).context("Invalid launcher configuration (TOML)")?;
    let mut table = toml_table(&edited)?;
    if migrate(&mut table)? {
        fs::write(&draft, crate::config::migrated_text(&edited, &table)?)?;
    }
    let _lock = lock(&dir.join("launcher.lock"), true)?;
    ensure!(
        contents(&path)? == before,
        "Launcher configuration changed while editing. Run chulch config again."
    );
    fs::File::options().write(true).open(&draft)?.sync_all()?;
    draft.persist(&path)?;
    Ok(path)
}

// Change just the workspace value so comments and other user preferences survive.
pub(crate) fn set_workspace(workspace: &Path) -> Result<()> {
    #[derive(Deserialize)]
    struct Location {
        workspace: Option<toml::Spanned<String>>,
    }
    let dir = crate::workspace::config_dir()?;
    fs::create_dir_all(&dir)?;
    let _lock = lock(&dir.join("launcher.lock"), true)?;
    let path = dir.join("launcher.toml");
    let mut text = match contents(&path)? {
        Some(bytes) => String::from_utf8(bytes)?
            .trim_start_matches('\u{feff}')
            .to_owned(),
        None => template()?,
    };
    let location: Location = toml::from_str(&text)?;
    let value = toml::Value::String(
        workspace
            .to_str()
            .context("Invalid Unicode workspace path")?
            .into(),
    )
    .to_string();
    if let Some(old) = location.workspace {
        text.replace_range(old.span(), &value);
    } else {
        text.insert_str(0, &format!("workspace = {value}\n"));
    }
    parse(text.as_bytes())?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn template() -> Result<String> {
    Ok(format!(
        r#"# workspace = 'D:\Games\Workspace'
# source = 'D:\Games\.minecraft'
# editor = "vim"
# java_homes = ['D:\Java\jdk-17']
# trace_downloads = false
# curseforge_api_key = ""

[jvm-default]
# min_memory = "1G"
# max_memory = "4G"
extra = ""

[game-default]
# width = 1280
# height = 720
# fullscreen = true
extra = ""

[mirrors]
# Tried in order. Use "official" for the publisher's original URL.
{}
[account]
# Choose "offline" or "microsoft". Sign-in credentials are stored separately.
active = "offline"
offline_name = "Player"
offline_uuid = "00000000-0000-4000-8000-000000000001"
# client_id = "your application client ID"
"#,
        toml::to_string(&Mirrors::default())?
    ))
}
