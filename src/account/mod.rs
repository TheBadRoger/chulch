mod service;

use crate::{Player, storage::paths::under, workspace::config_dir};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf};

const CLIENT_ID: Option<&str> = match option_env!("CHULCH_RESOLVED_APP_ID") {
    Some(id) if !id.is_empty() => {
        assert!(
            crate::launch::valid_uuid(id),
            "The resolved application ID must be a hyphenated UUID"
        );
        Some(id)
    }
    _ => None,
};

fn client_id() -> Result<&'static str> {
    CLIENT_ID.context("This build supports offline accounts only. Get the official release at https://github.com/TheBadRoger/chulch/releases.")
}

pub fn check_support() -> Result<()> {
    client_id().map(|_| ())
}

/// A Minecraft session issued after Microsoft sign-in and Java entitlement verification.
pub struct Session {
    client_id: &'static str,
    pub(crate) player: Player,
    pub(crate) access: String,
    pub(crate) xuid: String,
}

impl Session {
    // Only the canonical game argument receives the bearer token. Pack templates and
    // custom JVM options never expand to credentials.
    pub(crate) fn set_game_identity(&self, args: &mut Vec<String>) {
        let fields = [
            ("--username", self.player.name.as_str()),
            ("--uuid", &self.player.uuid),
            ("--accessToken", &self.access),
            ("--userType", "msa"),
            ("--clientId", self.client_id),
            ("--xuid", &self.xuid),
        ];
        let mut original = std::mem::take(args).into_iter().peekable();
        for (key, value) in fields {
            if !value.is_empty() {
                args.extend([key.to_owned(), value.to_owned()]);
            }
        }
        while let Some(arg) = original.next() {
            if arg == "--" {
                args.push(arg);
                args.extend(original);
                break;
            }
            let key = arg.split('=').next().unwrap_or(&arg);
            if fields.iter().any(|(k, _)| {
                key.trim_start_matches('-') == k.trim_start_matches('-') && key.starts_with('-')
            }) {
                if key == arg {
                    original.next_if(|s| !s.starts_with('-'));
                }
            } else {
                args.push(arg);
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    client: String,
    refresh: String,
    name: String,
    uuid: String,
}

struct Vault {
    path: PathBuf,
    _lock: fs::File,
}

impl Vault {
    fn open() -> Result<Self> {
        let dir = config_dir()?;
        fs::create_dir_all(&dir)?;
        Ok(Self {
            path: under(&dir, "microsoft-account.bin")?,
            _lock: crate::storage::lock(&under(&dir, "microsoft-account.lock")?, true)?,
        })
    }

    fn load(&self, client_id: &str) -> Result<Option<Saved>> {
        if !self.path.try_exists()? {
            return Ok(None);
        }
        let bytes = protect(&fs::read(&self.path)?, false)?;
        let saved: Saved =
            serde_json::from_slice(&bytes).context("Invalid saved account. Sign in again.")?;
        ensure!(
            saved.client.eq_ignore_ascii_case(client_id),
            "This account was saved for a different application. Run chulch account login again."
        );
        Ok(Some(saved))
    }

    fn save(&self, account: &Saved) -> Result<()> {
        let bytes = protect(&serde_json::to_vec(account)?, true)?;
        let mut file = tempfile::NamedTempFile::new_in(
            self.path.parent().context("Missing account directory")?,
        )?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
}

#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows_dpapi::{Scope, decrypt_data, encrypt_data};
    if encrypt {
        encrypt_data(data, Scope::User, None)
    } else {
        decrypt_data(data, Scope::User, None)
    }
    .context("Windows could not access the saved account for this user")
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>> {
    anyhow::bail!("Microsoft account storage requires Windows")
}

pub fn login() -> Result<String> {
    let id = client_id()?;
    let service = service::Service::new(id);
    let tokens = service.login()?;
    let refresh = tokens
        .refresh_token
        .context("Microsoft did not grant offline_access. Sign in again.")?;
    let session = service.minecraft(&tokens.access_token)?;
    Vault::open()?.save(&Saved {
        client: id.into(),
        refresh,
        name: session.player.name.clone(),
        uuid: session.player.uuid,
    })?;
    Ok(session.player.name)
}

pub fn status() -> Result<Option<(String, String)>> {
    let id = client_id()?;
    Ok(Vault::open()?.load(id)?.map(|s| (s.name, s.uuid)))
}

pub fn logout() -> Result<()> {
    let vault = Vault::open()?;
    if vault.path.try_exists()? {
        fs::remove_file(&vault.path)?;
    }
    Ok(())
}

pub fn session() -> Result<Session> {
    let id = client_id()?;
    let vault = Vault::open()?;
    let mut account = vault
        .load(id)?
        .context("No Microsoft account saved. Run chulch account login first.")?;
    let service = service::Service::new(id);
    let tokens = service.refresh(&account.refresh)?;
    if let Some(refresh) = tokens.refresh_token {
        account.refresh = refresh;
        vault.save(&account)?;
    }
    let session = service.minecraft(&tokens.access_token)?;
    ensure!(
        session.player.uuid == account.uuid,
        "Minecraft profile changed. Sign in again."
    );
    if session.player.name != account.name {
        account.name.clone_from(&session.player.name);
        vault.save(&account)?;
    }
    Ok(session)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn vault_round_trip_preserves_identity_and_protects_refresh_token() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let vault = Vault {
            path: dir.path().join("account.bin"),
            _lock: crate::storage::lock(&dir.path().join("account.lock"), true)?,
        };
        let mut saved = Saved {
            client: "APP".into(),
            refresh: "fake-refresh-for-test".into(),
            name: "Test".into(),
            uuid: "fixture-id".into(),
        };
        vault.save(&saved)?;
        let blob = fs::read(&vault.path)?;
        assert!(
            !blob
                .windows(saved.refresh.len())
                .any(|s| s == saved.refresh.as_bytes())
        );
        assert_eq!(vault.load("app")?.unwrap().refresh, saved.refresh);
        saved.client = "different-application".into();
        vault.save(&saved)?;
        assert!(
            vault
                .load("app")
                .err()
                .unwrap()
                .to_string()
                .contains("chulch account login")
        );
        Ok(())
    }
}
