//! Settings export and import (Options → Backup): every setting, or only the build profiles (to
//! share map marks and item rules). Personal data — the trade-site login (POESESSID), the account
//! name and the supporter code — is left out unless the user asks for it. Nothing of the file's
//! content is logged.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::settings::{self, MapProfile, Settings};

/// What a backup file holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Backup {
    /// "LazyPoe2", to recognise the file.
    pub app: String,
    pub version: String,
    /// "all" (every setting) or "profiles" (the build profiles only).
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Vec<MapProfile>>,
    /// Only when the user chose to keep personal data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poesessid: Option<String>,
}

/// What an import would bring, shown before it is applied.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub kind: String,
    pub version: String,
    pub profiles: Vec<String>,
    pub login: bool,
    pub account: bool,
}

/// The file picked, waiting for the user's "Apply".
static PENDING: Mutex<Option<Backup>> = Mutex::new(None);

/// Builds the backup of the settings as they are now.
pub fn build(app: &AppHandle, current: &Settings, profiles_only: bool, personal: bool) -> Result<Backup, String> {
    let mut backup = Backup {
        app: "LazyPoe2".into(),
        version: app.package_info().version.to_string(),
        kind: if profiles_only { "profiles" } else { "all" }.into(),
        ..Default::default()
    };
    if profiles_only {
        backup.profiles = Some(current.map_check.profiles.clone());
        return Ok(backup);
    }
    let mut copy = current.clone();
    // Local to this computer: not worth carrying over.
    copy.last_update_check = 0;
    copy.last_seen_version = String::new();
    if personal {
        backup.poesessid = crate::trade_session::get(app);
    } else {
        copy.trade.account = String::new();
        copy.supporter = None;
    }
    backup.settings = Some(serde_json::to_value(&copy).map_err(|e| e.to_string())?);
    Ok(backup)
}

/// The settings once a backup is applied over `current`.
pub fn merged(current: &Settings, backup: &Backup) -> Result<Settings, String> {
    if backup.kind == "profiles" {
        let mut next = current.clone();
        for mut profile in backup.profiles.clone().unwrap_or_default() {
            // Same name as one already there: "Ranger (2)".
            let base = profile.name.clone();
            let mut n = 2;
            while next.map_check.profiles.iter().any(|p| p.name == profile.name) {
                profile.name = format!("{base} ({n})");
                n += 1;
            }
            next.map_check.profiles.push(profile);
        }
        return Ok(next);
    }
    let value = backup.settings.clone().ok_or("This file holds no settings.")?;
    let mut next: Settings = serde_json::from_value(value).map_err(|_| "This file's settings can't be read.".to_string())?;
    next.migrate();
    next.last_update_check = current.last_update_check;
    next.last_seen_version = current.last_seen_version.clone();
    // Left out of the file: keep this computer's own.
    if next.trade.account.is_empty() {
        next.trade.account = current.trade.account.clone();
    }
    if next.supporter.is_none() {
        next.supporter = current.supporter.clone();
    }
    Ok(next)
}

/// Reads a backup file's text.
pub fn parse(text: &str) -> Result<Backup, String> {
    let mut backup: Backup = serde_json::from_str(text).map_err(|_| "This isn't a LazyPoe2 settings file.".to_string())?;
    if backup.app != "LazyPoe2" || (backup.kind != "all" && backup.kind != "profiles") {
        return Err("This isn't a LazyPoe2 settings file.".into());
    }
    if backup.kind == "profiles" {
        backup.settings = None;
        backup.poesessid = None;
    }
    Ok(backup)
}

/// The POESESSID this backup will actually apply (only full backups with a valid hex session id).
fn login_to_apply(backup: &Backup) -> Option<&str> {
    if backup.kind != "all" {
        return None;
    }
    backup.poesessid.as_deref().filter(|id| id.len() >= 16 && id.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Preview of what applying `backup` over `current` would change.
pub fn summarize(current: &Settings, backup: &Backup) -> Result<ImportSummary, String> {
    let profiles = match backup.kind.as_str() {
        "profiles" => backup.profiles.clone().unwrap_or_default(),
        _ => merged(current, backup)?.map_check.profiles,
    };
    let account = backup.kind == "all"
        && backup
            .settings
            .as_ref()
            .and_then(|s| s.pointer("/trade/account"))
            .and_then(|a| a.as_str())
            .is_some_and(|a| !a.is_empty());
    Ok(ImportSummary {
        kind: backup.kind.clone(),
        version: backup.version.clone(),
        profiles: profiles.into_iter().map(|p| p.name).collect(),
        login: login_to_apply(backup).is_some(),
        account,
    })
}

/// Asks where to save, then writes the backup. Returns false when the user cancelled.
#[tauri::command]
pub async fn export_settings(app: AppHandle, window: WebviewWindow, profiles_only: bool, personal: bool) -> Result<bool, String> {
    let backup = build(&app, &settings::current(&app), profiles_only, personal)?;
    let name = if profiles_only { "LazyPoe2-profiles.json" } else { "LazyPoe2-settings.json" };
    let picked = app
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("LazyPoe2 settings", &["json"])
        .set_file_name(name)
        .blocking_save_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(false) };
    let json = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    crate::log::line(format!("Settings exported ({}{}).", backup.kind, if personal { ", with personal data" } else { "" }));
    Ok(true)
}

/// Asks for a file and reads it; applied only by `import_apply`. None when the user cancelled.
#[tauri::command]
pub async fn import_pick(app: AppHandle, window: WebviewWindow) -> Result<Option<ImportSummary>, String> {
    let picked = app.dialog().file().set_parent(&window).add_filter("LazyPoe2 settings", &["json"]).blocking_pick_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    let text = std::fs::read_to_string(&path).map_err(|_| "This file can't be read.".to_string())?;
    let backup = parse(&text)?;
    let summary = summarize(&settings::current(&app), &backup)?;
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(backup);
    Ok(Some(summary))
}

/// The settings once `backup` is applied over `current`; keep_account: this computer's account name
/// stays, with its login (the file's login couldn't be saved).
fn imported(current: &Settings, backup: &Backup, keep_account: bool) -> Result<Settings, String> {
    let mut next = merged(current, backup)?;
    if keep_account {
        next.trade.account = current.trade.account.clone();
    }
    Ok(next)
}

/// Told when the settings can't be saved and the previous login can't be put back either.
const LOGIN_NOT_RESTORED: &str = "The settings couldn't be saved, and your previous trade-site login couldn't be put back: sign in again (Options → Price check).";

/// Imports `backup`: its login first (if any), then the settings, so an account name is never left
/// with another account's login. A login that can't be saved leaves the previous one, with this
/// computer's account name, and the rest is imported: Ok(false). Settings that can't be saved put
/// the previous login back: nothing changes.
fn apply_backup(
    backup: &Backup,
    previous_login: Option<String>,
    mut store_login: impl FnMut(Option<String>) -> Result<(), String>,
    save_settings: impl FnOnce(bool) -> Result<(), String>,
) -> Result<bool, String> {
    let Some(id) = login_to_apply(backup) else {
        save_settings(false)?;
        return Ok(true);
    };
    if store_login(Some(id.to_string())).is_err() {
        save_settings(true)?;
        return Ok(false);
    }
    if let Err(e) = save_settings(false) {
        store_login(previous_login).map_err(|_| LOGIN_NOT_RESTORED.to_string())?;
        return Err(e);
    }
    Ok(true)
}

/// Applies the file picked by `import_pick` (or forgets it when `apply` is false). False: imported,
/// except the file's login, which couldn't be saved (the previous login and account name are kept).
#[tauri::command]
pub async fn import_apply(app: AppHandle, apply: bool) -> Result<bool, String> {
    let Some(backup) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return Err("No file to import.".into());
    };
    if !apply {
        return Ok(true);
    }
    tauri::async_runtime::spawn_blocking(move || -> Result<bool, String> {
        let complete = apply_backup(
            &backup,
            login_to_apply(&backup).and_then(|_| crate::trade_session::get(&app)),
            // Its errors name no secret (file and encryption errors only).
            |login| crate::trade_session::store(&app, login).inspect_err(|e| crate::log::line(format!("Import: trade-site login not saved ({e})."))),
            |keep_account| {
                settings::try_update(&app, |current| {
                    *current = imported(current, &backup, keep_account)?;
                    Ok(())
                })
                .map(|_| ())
            },
        )?;
        crate::log::line(format!("Settings imported ({}{}).", backup.kind, if complete { "" } else { ", without the trade-site login" }));
        Ok(complete)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> MapProfile {
        MapProfile { name: name.into(), ..Default::default() }
    }

    #[test]
    fn profiles_are_added_with_new_names() {
        let mut current = Settings::default();
        current.map_check.profiles = vec![profile("Ranger")];
        let backup = Backup { app: "LazyPoe2".into(), kind: "profiles".into(), profiles: Some(vec![profile("Ranger"), profile("Witch")]), ..Default::default() };
        let names: Vec<_> = merged(&current, &backup).unwrap().map_check.profiles.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Ranger", "Ranger (2)", "Witch"]);
    }

    #[test]
    fn personal_data_left_out_is_kept_from_this_computer() {
        let mut file = Settings::default();
        file.language = "fr".into();
        let backup = Backup { app: "LazyPoe2".into(), kind: "all".into(), settings: Some(serde_json::to_value(&file).unwrap()), ..Default::default() };
        let mut current = Settings::default();
        current.trade.account = "Me#1234".into();
        current.last_seen_version = "0.3.12".into();
        let next = merged(&current, &backup).unwrap();
        assert_eq!(next.language, "fr");
        assert_eq!(next.trade.account, "Me#1234");
        assert_eq!(next.last_seen_version, "0.3.12");
    }

    /// A full backup with a login and an account name (synthetic values, no real login).
    fn full_backup_with_login() -> Backup {
        let mut file = Settings::default();
        file.language = "fr".into();
        file.trade.account = "FileAccount#0001".into();
        Backup {
            app: "LazyPoe2".into(),
            kind: "all".into(),
            settings: Some(serde_json::to_value(&file).unwrap()),
            poesessid: Some("0123456789abcdef0123456789abcdef".into()),
            ..Default::default()
        }
    }

    fn this_computer() -> Settings {
        let mut current = Settings::default();
        current.trade.account = "ThisComputer#0002".into();
        current
    }

    const OLD_LOGIN: &str = "fedcba9876543210fedcba9876543210";

    #[test]
    fn a_login_that_cant_be_saved_keeps_the_previous_login_and_account_and_imports_the_rest() {
        let backup = full_backup_with_login();
        let mut current = this_computer();
        let mut login = Some(OLD_LOGIN.to_string());
        let result = apply_backup(
            &backup,
            login.clone(),
            |value| {
                if value.as_deref() == Some(OLD_LOGIN) {
                    login = value;
                    Ok(())
                } else {
                    Err("disk write denied".into())
                }
            },
            |keep_account| {
                current = imported(&current, &backup, keep_account)?;
                Ok(())
            },
        );
        assert_eq!(result, Ok(false));
        assert_eq!(current.language, "fr");
        assert_eq!(current.trade.account, "ThisComputer#0002");
        assert_eq!(login.as_deref(), Some(OLD_LOGIN));
    }

    #[test]
    fn settings_that_cant_be_saved_put_the_previous_login_back() {
        let backup = full_backup_with_login();
        let mut login = Some(OLD_LOGIN.to_string());
        let result = apply_backup(
            &backup,
            login.clone(),
            |value| {
                login = value;
                Ok(())
            },
            |_| Err("disk write denied".into()),
        );
        assert_eq!(result, Err("disk write denied".to_string()));
        assert_eq!(login.as_deref(), Some(OLD_LOGIN));

        // No login before: none after either.
        let mut login: Option<String> = None;
        let result = apply_backup(
            &backup,
            None,
            |value| {
                login = value;
                Ok(())
            },
            |_| Err("disk write denied".into()),
        );
        assert!(result.is_err());
        assert!(login.is_none());

        // Neither saved nor put back: told to sign in again.
        let mut stored = 0;
        let result = apply_backup(
            &backup,
            Some(OLD_LOGIN.to_string()),
            |_| {
                stored += 1;
                if stored == 1 { Ok(()) } else { Err("disk write denied".into()) }
            },
            |_| Err("disk write denied".into()),
        );
        assert_eq!(result, Err(LOGIN_NOT_RESTORED.to_string()));
    }

    #[test]
    fn a_valid_full_import_brings_the_login_and_account_name() {
        let backup = full_backup_with_login();
        let mut current = this_computer();
        let mut login = Some(OLD_LOGIN.to_string());
        let result = apply_backup(
            &backup,
            login.clone(),
            |value| {
                login = value;
                Ok(())
            },
            |keep_account| {
                current = imported(&current, &backup, keep_account)?;
                Ok(())
            },
        );
        assert_eq!(result, Ok(true));
        assert_eq!(current.language, "fr");
        assert_eq!(current.trade.account, "FileAccount#0001");
        assert_eq!(login.as_deref(), Some("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn imports_without_a_login_never_touch_it() {
        let profiles = Backup { app: "LazyPoe2".into(), kind: "profiles".into(), profiles: Some(vec![profile("Monk")]), ..Default::default() };
        let mut current = this_computer();
        let result = apply_backup(
            &profiles,
            Some(OLD_LOGIN.to_string()),
            |_| panic!("no login to store"),
            |keep_account| {
                current = imported(&current, &profiles, keep_account)?;
                Ok(())
            },
        );
        assert_eq!(result, Ok(true));
        assert_eq!(current.map_check.profiles.len(), 2);
        assert_eq!(current.trade.account, "ThisComputer#0002");

        // The settings can't be saved: the error, nothing else.
        let without_login = Backup { poesessid: None, ..full_backup_with_login() };
        let result = apply_backup(&without_login, Some(OLD_LOGIN.to_string()), |_| panic!("no login to store"), |_| Err("disk write denied".into()));
        assert_eq!(result, Err("disk write denied".to_string()));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"app":"LazyPoe2","kind":"profiles","profiles":[]}"#).is_ok());
    }

    #[test]
    fn profiles_backup_strips_login_and_settings() {
        let json = r#"{
            "app": "LazyPoe2",
            "version": "0.3.23",
            "kind": "profiles",
            "profiles": [{"name": "Monk"}],
            "settings": {"language": "fr", "trade": {"account": "Other#9999"}},
            "poesessid": "0123456789abcdef0123456789abcdef"
        }"#;
        let parsed = parse(json).unwrap();
        assert!(parsed.settings.is_none());
        assert!(parsed.poesessid.is_none());
        assert!(login_to_apply(&parsed).is_none());

        let current = Settings::default();
        let summary = summarize(&current, &parsed).unwrap();
        assert_eq!(summary.kind, "profiles");
        assert_eq!(summary.profiles, ["Monk"]);
        assert!(!summary.login);
        assert!(!summary.account);

        // Even if constructed directly without parse(), profiles backup never applies a login or account.
        let direct = Backup {
            app: "LazyPoe2".into(),
            kind: "profiles".into(),
            profiles: Some(vec![profile("Monk")]),
            settings: Some(serde_json::json!({"trade": {"account": "Other#9999"}})),
            poesessid: Some("0123456789abcdef0123456789abcdef".into()),
            ..Default::default()
        };
        assert!(login_to_apply(&direct).is_none());
        let direct_summary = summarize(&current, &direct).unwrap();
        assert!(!direct_summary.login);
        assert!(!direct_summary.account);
    }

    #[test]
    fn full_backup_summary_matches_applicable_login() {
        let current = Settings::default();
        let valid = Backup {
            app: "LazyPoe2".into(),
            kind: "all".into(),
            settings: Some(serde_json::to_value(&current).unwrap()),
            poesessid: Some("0123456789abcdef0123456789abcdef".into()),
            ..Default::default()
        };
        assert!(login_to_apply(&valid).is_some());
        assert!(summarize(&current, &valid).unwrap().login);

        let invalid = Backup { poesessid: Some("not-a-valid-hex-id".into()), ..valid };
        assert!(login_to_apply(&invalid).is_none());
        assert!(!summarize(&current, &invalid).unwrap().login);
    }

    #[test]
    fn full_backup_migrates_legacy_defaults_and_preserves_unversioned_custom_levels() {
        let current = Settings::default();

        let legacy_backup = Backup {
            app: "LazyPoe2".into(),
            kind: "all".into(),
            settings: Some(serde_json::json!({
                "itemCheck": {
                    "levels": [
                        { "min": null, "max": 20, "label": "Bad gear" },
                        { "min": 20, "max": 40, "label": "Good gear" },
                        { "min": 40, "max": null, "label": "Awesome gear" }
                    ]
                }
            })),
            ..Default::default()
        };
        let migrated = merged(&current, &legacy_backup).unwrap();
        assert_eq!(migrated.item_check.levels[1].min, Some(300.0));
        assert_eq!(migrated.item_check.levels_version, settings::ItemCheck::LEVELS_VERSION);

        let custom_backup = Backup {
            app: "LazyPoe2".into(),
            kind: "all".into(),
            settings: Some(serde_json::json!({
                "itemCheck": {
                    "levels": [
                        { "min": 0, "max": 15, "label": "Low" },
                        { "min": 15, "max": 35, "label": "Mid" },
                        { "min": 35, "label": "Top" }
                    ]
                }
            })),
            ..Default::default()
        };
        let custom = merged(&current, &custom_backup).unwrap();
        assert_eq!(custom.item_check.levels[0].label, "Low");
        assert_eq!(custom.item_check.levels[0].max, Some(15.0));
        assert_eq!(custom.item_check.levels[2].min, Some(35.0));
        assert_eq!(custom.item_check.levels_version, settings::ItemCheck::LEVELS_VERSION);
    }
}
