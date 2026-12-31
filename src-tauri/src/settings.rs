use crate::display::Res;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use winreg::{enums::*, RegKey};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub theme: String,
    pub auto_start: bool,
    pub start_minimized: bool,
    pub minimize_to_tray: bool,
    pub auto_start_core: bool,
    pub auto_close_on_pause_sec: Option<u32>,
    pub shortcuts: [String; 3],
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            auto_start: false,
            start_minimized: false,
            minimize_to_tray: true,
            auto_start_core: true,
            auto_close_on_pause_sec: Some(10),
            shortcuts: [
                "Ctrl+Alt+F9".into(),
                "Ctrl+Alt+F10".into(),
                "Ctrl+Alt+Shift+F11".into(),
            ],
        }
    }
}
pub fn resolve_data_dir(exe_dir: &Path, local_app_data: &Path) -> PathBuf {
    if exe_dir.join("portable.flag").is_file() || exe_dir.join("core").is_dir() {
        exe_dir.join("data")
    } else {
        local_app_data.join("AirScreen").join("data")
    }
}
pub fn is_portable() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("portable.flag").is_file()))
        .unwrap_or(false)
}
pub fn data_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
    resolve_data_dir(&exe_dir, &local)
}
pub fn dir() -> PathBuf {
    data_dir()
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub fn read() -> Prefs {
    let mut p: Prefs = fs::read(dir().join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    p.auto_start = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>("AirScreen"))
        .is_ok();
    p
}
fn autorun(enabled: bool) -> std::io::Result<()> {
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    if enabled {
        k.set_value(
            "AirScreen",
            &format!("\"{}\"", std::env::current_exe()?.display()),
        )
    } else {
        match k.delete_value("AirScreen") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            v => v,
        }
    }
}
pub fn save(p: &Prefs, old: &Prefs) -> Res<()> {
    if !matches!(p.theme.as_str(), "system" | "light" | "dark") {
        return Err("主题无效".into());
    }
    if p.auto_close_on_pause_sec.is_some_and(|sec| sec > 600) {
        return Err("暂停后自动释放时长无效".into());
    }
    let write = || -> std::io::Result<()> {
        let base = dir();
        fs::create_dir_all(&base)?;
        let tmp = base.join("settings.tmp");
        let dest = base.join("settings.json");
        fs::write(&tmp, serde_json::to_vec_pretty(p)?)?;
        if dest.exists() {
            fs::copy(&dest, base.join("settings.bak"))?;
        }
        if old.auto_start != p.auto_start {
            autorun(p.auto_start)?;
        }
        if let Err(e) = fs::rename(tmp, dest) {
            if old.auto_start != p.auto_start {
                let _ = autorun(old.auto_start);
            }
            return Err(e);
        }
        Ok(())
    };
    write().map_err(|_| "偏好保存失败，请检查文件权限".into())
}
pub fn bind(app: &AppHandle, keys: &[String; 3], on_trigger: fn(&AppHandle, &str)) -> Res<()> {
    let global = app.global_shortcut();
    global.unregister_all().map_err(|_| "无法更新快捷键")?;
    let mut error = String::new();
    for (i, key) in keys.iter().enumerate() {
        if key.is_empty() {
            continue;
        }
        let Ok(sc) = key.parse::<Shortcut>() else {
            error = format!("{key} 不是有效快捷键");
            continue;
        };
        if !key.contains('+')
            || global.is_registered(sc)
            || global
                .on_shortcut(sc, move |a, _, ev| {
                    if ev.state() == ShortcutState::Pressed {
                        on_trigger(a, ["toggle", "mode", "safe"][i])
                    }
                })
                .is_err()
        {
            error = format!("快捷键 {key} 已占用或不受支持")
        }
    }
    if error.is_empty() {
        Ok(())
    } else {
        Err(error)
    }
}
pub fn log(s: &str) {
    let base = dir();
    let _ = fs::create_dir_all(&base);
    let file = base.join("events.log");
    if fs::metadata(&file).is_ok_and(|m| m.len() >= 128 * 1024) {
        let _ = fs::rename(&file, base.join("events.previous.log"));
    }
    if let Ok(mut out) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(
            out,
            "{}  {}",
            chrono::Local::now().format("%m-%d %H:%M:%S"),
            s
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_data_dir_isolates_portable_from_localappdata() {
        let base = std::env::temp_dir().join(format!("airscreen-dir-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let portable_exe = base.join("portable");
        let installed_exe = base.join("installed");
        let local_app = base.join("localapp");
        fs::create_dir_all(&portable_exe).unwrap();
        fs::create_dir_all(&installed_exe).unwrap();
        fs::write(portable_exe.join("portable.flag"), b"").unwrap();

        assert_eq!(resolve_data_dir(&portable_exe, &local_app), portable_exe.join("data"));
        assert_eq!(
            resolve_data_dir(&installed_exe, &local_app),
            local_app.join("AirScreen").join("data")
        );

        // Adjacent core directory also keeps data inside app dir
        let core_exe = base.join("with_core");
        fs::create_dir_all(core_exe.join("core")).unwrap();
        assert_eq!(resolve_data_dir(&core_exe, &local_app), core_exe.join("data"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn prefs_defaults_enable_auto_start_core() {
        let p: Prefs = serde_json::from_str("{}").unwrap();
        assert!(p.auto_start_core);
        assert!(p.minimize_to_tray);
        assert!(!p.auto_start);
        assert_eq!(p.auto_close_on_pause_sec, Some(10));
    }

    #[test]
    fn prefs_auto_close_on_pause_deserializes_null_zero_and_seconds() {
        let omitted: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(omitted.auto_close_on_pause_sec, Some(10));

        let off: Prefs = serde_json::from_str(r#"{"autoCloseOnPauseSec": null}"#).unwrap();
        assert_eq!(off.auto_close_on_pause_sec, None);

        let immediate: Prefs = serde_json::from_str(r#"{"autoCloseOnPauseSec": 0}"#).unwrap();
        assert_eq!(immediate.auto_close_on_pause_sec, Some(0));

        let custom: Prefs = serde_json::from_str(r#"{"autoCloseOnPauseSec": 30}"#).unwrap();
        assert_eq!(custom.auto_close_on_pause_sec, Some(30));
    }
}
