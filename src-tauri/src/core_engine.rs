use crate::{
    core_cred::CoreCred,
    display::{wide_text, Res},
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    NetworkManagement::IpHelper::*,
    System::{Diagnostics::ToolHelp::*, JobObjects::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};
use winreg::{enums::*, RegKey};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FIREWALL_RULE: &str = "AirScreen Core";

#[derive(Clone, Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreHost {
    pub bundled: bool,
    pub running: bool,
    pub version: String,
    pub host_name: String,
    pub port: u16,
    pub mgmt_port: u16,
    pub ips: Vec<String>,
    pub authenticated: bool,
    pub conflict_error: String,
    pub core_dir: PathBuf,
    pub exe: PathBuf,
    #[serde(skip)]
    pub pid: u32,
    #[serde(skip)]
    pub start: i64,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DriverStatus {
    pub installed: bool,
    pub version: String,
    pub bundled: bool,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FirewallStatus {
    pub allowed: bool,
    pub exe_path: String,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LegacyApolloInfo {
    pub config_dir: String,
    pub paired_count: usize,
    pub adapter_name: String,
    pub has_credentials: bool,
}

#[derive(Clone, Default, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MigrationSummary {
    pub paired_count: usize,
    pub adapter_name: String,
    pub restarted: bool,
}

pub struct CoreSupervisor {
    child: Option<Child>,
    job: HANDLE,
    pub pid: u32,
    pub start: i64,
    pub core_dir: PathBuf,
    pub exe: PathBuf,
    pub port: u16,
    pub running_port: u16,
    pub tray_suppressed: bool,
    pub conflict_error: String,
}

unsafe impl Send for CoreSupervisor {}

impl Default for CoreSupervisor {
    fn default() -> Self {
        let mut sup = Self {
            child: None,
            job: null_mut(),
            pid: 0,
            start: 0,
            core_dir: PathBuf::new(),
            exe: PathBuf::new(),
            port: 47989,
            running_port: 0,
            tray_suppressed: false,
            conflict_error: String::new(),
        };
        if let Ok((dir, exe)) = Self::locate() {
            sup.core_dir = dir;
            sup.exe = exe;
            sup.port = sup.read_configured_port();
        }
        sup
    }
}

impl Drop for CoreSupervisor {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !self.job.is_null() {
            unsafe {
                CloseHandle(self.job);
            }
            self.job = null_mut();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn shell(verb: &str, file: &str, args: &str, dir: &str, show: i32) -> Res<()> {
    let d = if dir.is_empty() {
        None
    } else {
        Some(wide(dir))
    };
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            wide(verb).as_ptr(),
            wide(file).as_ptr(),
            wide(args).as_ptr(),
            d.as_ref().map_or(null(), |v| v.as_ptr()),
            show,
        )
    } as isize;
    if r <= 32 {
        Err("操作已取消或权限不足".into())
    } else {
        Ok(())
    }
}

pub fn open_folder(path: &Path) -> Res<()> {
    shell("open", &path.to_string_lossy(), "", "", SW_SHOWNORMAL)
}

pub fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "AirScreen-PC".into())
}

pub fn ips() -> Vec<String> {
    let mut result = vec![];
    unsafe {
        let mut bytes = 0;
        GetIpAddrTable(null_mut(), &mut bytes, 0);
        let mut data = vec![0u32; bytes as usize / 4 + 2];
        if GetIpAddrTable(data.as_mut_ptr().cast(), &mut bytes, 0) == 0 {
            let rows = data.as_ptr().add(1).cast::<MIB_IPADDRROW_XP>();
            for i in 0..data[0] as usize {
                let ip = Ipv4Addr::from((*rows.add(i)).dwAddr.to_ne_bytes());
                if ip.is_private() && !result.contains(&ip.to_string()) {
                    result.push(ip.to_string());
                }
            }
        }
    }
    result
}

pub fn parse_dxgi_adapters(output: &str) -> (Vec<String>, Option<String>) {
    let mut adapters = Vec::new();
    let mut primary = None;
    let mut current: Option<String> = None;
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Device Name") {
            if let Some((_, val)) = rest.split_once(':') {
                let name = val.trim().to_string();
                if !name.is_empty() && !name.contains("Microsoft Basic Render") {
                    if !adapters.contains(&name) {
                        adapters.push(name.clone());
                    }
                    current = Some(name);
                } else {
                    current = None;
                }
            }
        } else if let Some(rest) = line.strip_prefix("AttachedToDesktop") {
            if let Some((_, val)) = rest.split_once(':') {
                if val.trim().eq_ignore_ascii_case("yes") && primary.is_none() {
                    if let Some(name) = &current {
                        primary = Some(name.clone());
                    }
                }
            }
        }
    }
    (adapters, primary)
}

pub fn list_adapters(core_dir: &Path) -> (Vec<String>, Option<String>) {
    let tool = core_dir.join("tools").join("dxgi-info.exe");
    if !tool.is_file() {
        return (vec![], None);
    }
    let Ok(out) = Command::new(&tool)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return (vec![], None);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    parse_dxgi_adapters(&text)
}

pub fn parse_conf(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.split('#').next().unwrap_or("").trim();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key.to_string(), val.to_string());
            }
        }
    }
    map
}

pub fn render_conf(map: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (k, v) in map {
        if !v.trim().is_empty() {
            out.push_str(k);
            out.push_str(" = ");
            out.push_str(v.trim());
            out.push('\n');
        }
    }
    out
}

pub fn streams_audio(map: &BTreeMap<String, String>) -> bool {
    map.get("stream_audio").map_or(true, |v| {
        !matches!(v.to_ascii_lowercase().as_str(), "disabled" | "false" | "no" | "off" | "0")
    })
}

pub fn ensure_default_conf(
    existing: Option<&str>,
    host: &str,
    preferred_adapter: Option<&str>,
) -> String {
    let mut map = existing.map(parse_conf).unwrap_or_default();
    // Let Windows change endpoints during a stream without Apollo forcing the virtual sink back.
    map.insert("keep_sink_default".into(), "disabled".into());
    // Keep loopback on the initial endpoint so local playback stays off the tablet.
    map.insert("auto_capture_sink".into(), "disabled".into());
    // Always enforce loopback-only management API, safe log level, and trimmed core tray controls.
    map.insert("origin_web_ui_allowed".into(), "pc".into());
    map.insert("min_log_level".into(), "info".into());
    map.insert("hide_tray_controls".into(), "enabled".into());
    map.entry("sunshine_name".into())
        .or_insert_with(|| host.trim().to_string());
    if existing.is_none() {
        if let Some(adapter) = preferred_adapter.filter(|s| !s.trim().is_empty()) {
            map.insert("adapter_name".into(), adapter.trim().to_string());
        }
    }
    render_conf(&map)
}

pub fn parse_pnputil_sudovda(output: &str) -> (bool, String) {
    let mut is_sudo = false;
    let mut version = String::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if is_sudo {
                return (true, version);
            }
            is_sudo = false;
            version.clear();
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("sudovda.inf") {
            is_sudo = true;
        } else if let Some((_, val)) = line.split_once(':') {
            let key = line.split(':').next().unwrap_or("").to_ascii_lowercase();
            if key.contains("version") || key.contains("版本") {
                if let Some(last) = val.split_whitespace().last() {
                    version = last.to_string();
                }
            }
        }
    }
    if is_sudo {
        (true, version)
    } else {
        (false, String::new())
    }
}

pub fn driver_status(core_dir: &Path) -> DriverStatus {
    let bundled = core_dir
        .join("drivers")
        .join("sudovda")
        .join("SudoVDA.inf")
        .is_file();
    let out = Command::new("cmd.exe")
        .args(["/c", "chcp 65001 >nul && pnputil.exe /enum-drivers"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let (installed, version) = out
        .ok()
        .map(|o| parse_pnputil_sudovda(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or((false, String::new()));
    DriverStatus {
        installed,
        version,
        bundled,
    }
}

pub fn install_driver(core_dir: &Path) -> Res<()> {
    let drv_dir = core_dir.join("drivers").join("sudovda");
    let bat = drv_dir.join("install.bat");
    if !bat.is_file() {
        return Err("内置 SudoVDA 驱动包缺失".into());
    }
    shell(
        "runas",
        "cmd.exe",
        "/c install.bat",
        &drv_dir.to_string_lossy(),
        SW_HIDE,
    )?;
    for _ in 0..30 {
        thread::sleep(Duration::from_millis(400));
        if driver_status(core_dir).installed {
            return Ok(());
        }
    }
    Err("未能确认 SudoVDA 驱动安装完成，请稍后刷新查看".into())
}

fn encode_ps_utf16le_base64(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for u in script.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn parse_firewall_rule_json(raw: &str, expected_exe: &Path) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
        return false;
    };
    let needle = expected_exe.to_string_lossy().to_ascii_lowercase();
    let check_item = |item: &serde_json::Value| -> bool {
        let enabled = item["Enabled"].as_i64() == Some(1)
            || item["Enabled"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true"));
        let allow = item["Action"].as_i64() == Some(2)
            || item["Action"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("allow"));
        let inbound = item["Direction"].as_i64() == Some(1)
            || item["Direction"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("inbound"));
        let prog = item["Program"].as_str().unwrap_or("").to_ascii_lowercase();
        enabled && allow && inbound && prog == needle
    };
    match val {
        serde_json::Value::Array(arr) => arr.iter().any(check_item),
        serde_json::Value::Object(_) => check_item(&val),
        _ => false,
    }
}

pub fn firewall_status(exe: &Path) -> FirewallStatus {
    let exe_str = exe.to_string_lossy().to_string();
    let mut allowed = false;
    if exe.is_file() {
        let ps = format!(
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
             $r=Get-NetFirewallRule -DisplayName '{FIREWALL_RULE}' -ErrorAction SilentlyContinue; \
             if($r){{ @($r | ForEach-Object {{ $f=$_ | Get-NetFirewallApplicationFilter; \
             [PSCustomObject]@{{ Enabled=[int]$_.Enabled; Action=[int]$_.Action; Direction=[int]$_.Direction; Program=$f.Program }} }}) | ConvertTo-Json -Compress }} else {{ '[]' }}"
        );
        let enc = encode_ps_utf16le_base64(&ps);
        if let Ok(out) = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &enc])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                allowed = parse_firewall_rule_json(&String::from_utf8_lossy(&out.stdout), exe);
            }
        }
    }
    FirewallStatus {
        allowed,
        exe_path: exe_str,
    }
}

pub fn allow_firewall(exe: &Path) -> Res<()> {
    if !exe.is_file() {
        return Err("未找到内置串流核心文件".into());
    }
    let path_str = exe.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "Remove-NetFirewallRule -DisplayName '{FIREWALL_RULE}' -ErrorAction SilentlyContinue; \
         New-NetFirewallRule -DisplayName '{FIREWALL_RULE}' -Direction Inbound -Action Allow -Protocol TCP -Program '{path_str}' -Profile Any | Out-Null; \
         New-NetFirewallRule -DisplayName '{FIREWALL_RULE}' -Direction Inbound -Action Allow -Protocol UDP -Program '{path_str}' -Profile Any | Out-Null"
    );
    let enc = encode_ps_utf16le_base64(&ps);
    shell(
        "runas",
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        &format!("-NoProfile -NonInteractive -EncodedCommand {enc}"),
        "",
        SW_HIDE,
    )?;
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(350));
        if firewall_status(exe).allowed {
            return Ok(());
        }
    }
    Err("未能确认防火墙规则生效，请检查系统防火墙设置".into())
}

pub fn merge_legacy_state_json(legacy_raw: &str) -> Res<(String, usize)> {
    let mut doc: serde_json::Value =
        serde_json::from_str(legacy_raw).map_err(|_| "旧版状态文件格式无效")?;
    let obj = doc.as_object_mut().ok_or("旧版状态文件结构无效")?;
    obj.remove("username");
    obj.remove("password");
    obj.remove("salt");
    if let Some(root) = obj.get_mut("root").and_then(|v| v.as_object_mut()) {
        root.remove("username");
        root.remove("password");
        root.remove("salt");
    }
    let count = obj
        .get("root")
        .and_then(|r| r.get("named_devices").or_else(|| r.get("named_certs")))
        .and_then(|a| a.as_array())
        .map_or(0, Vec::len);
    let rendered = serde_json::to_string_pretty(&doc).map_err(|_| "序列化迁移状态失败")?;
    Ok((rendered, count))
}

fn copy_dir_files(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            fs::copy(&path, dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

pub fn migrate_legacy_dir(
    source_config_dir: &Path,
    target_config_dir: &Path,
) -> Res<MigrationSummary> {
    if !source_config_dir.is_dir() {
        return Err("未找到指定的旧版 Apollo 配置目录".into());
    }

    // Validate and parse legacy files BEFORE mutating target_config_dir.
    let src_state = source_config_dir.join("sunshine_state.json");
    let parsed_state = if src_state.is_file() {
        let raw = fs::read_to_string(&src_state).map_err(|_| "读取旧版配对状态失败")?;
        Some(merge_legacy_state_json(&raw)?)
    } else {
        None
    };

    let legacy_conf_map = fs::read_to_string(source_config_dir.join("sunshine.conf"))
        .ok()
        .map(|s| parse_conf(&s))
        .unwrap_or_default();

    fs::create_dir_all(target_config_dir).map_err(|_| "无法创建目标配置目录")?;

    // Back up existing target files before overwriting.
    let backup = target_config_dir.join("backup-before-migrate");
    for name in ["sunshine.conf", "sunshine_state.json", "apps.json"] {
        let existing = target_config_dir.join(name);
        if existing.is_file() {
            let _ = fs::create_dir_all(&backup);
            let _ = fs::copy(&existing, backup.join(name));
        }
    }
    if target_config_dir.join("credentials").is_dir() {
        let _ = copy_dir_files(
            &target_config_dir.join("credentials"),
            &backup.join("credentials"),
        );
    }

    // Copy TLS server credentials so existing paired Moonlight clients trust the server identity.
    let src_creds = source_config_dir.join("credentials");
    if src_creds.is_dir() {
        copy_dir_files(&src_creds, &target_config_dir.join("credentials"))
            .map_err(|_| "复制旧版服务端证书失败")?;
    }

    // Copy apps.json if present.
    let src_apps = source_config_dir.join("apps.json");
    if src_apps.is_file() {
        fs::copy(&src_apps, target_config_dir.join("apps.json"))
            .map_err(|_| "复制旧版应用列表失败")?;
    }

    // Write validated sunshine_state.json keeping uniqueid + paired devices, stripping old admin password.
    let mut paired_count = 0;
    if let Some((merged, count)) = parsed_state {
        paired_count = count;
        fs::write(target_config_dir.join("sunshine_state.json"), merged)
            .map_err(|_| "写入迁移配对状态失败")?;
    }

    // Merge adapter_name & sunshine_name from legacy sunshine.conf while enforcing AirScreen defaults.
    let mut adapter_name = String::new();
    let existing_target_conf = fs::read_to_string(target_config_dir.join("sunshine.conf")).ok();
    let mut merged_map = existing_target_conf
        .as_deref()
        .map(parse_conf)
        .unwrap_or_default();
    if let Some(ad) = legacy_conf_map.get("adapter_name") {
        adapter_name = ad.clone();
        merged_map.insert("adapter_name".into(), ad.clone());
    }
    if let Some(sn) = legacy_conf_map.get("sunshine_name") {
        merged_map.insert("sunshine_name".into(), sn.clone());
    }
    let rendered = ensure_default_conf(Some(&render_conf(&merged_map)), &hostname(), None);
    fs::write(target_config_dir.join("sunshine.conf"), rendered)
        .map_err(|_| "写入迁移配置失败")?;

    Ok(MigrationSummary {
        paired_count,
        adapter_name,
        restarted: false,
    })
}

fn reg_hklm(key: &str, field: &str) -> String {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(key)
        .and_then(|k| k.get_value(field))
        .unwrap_or_default()
}

pub fn detect_legacy_apollo(own_core_dir: &Path) -> Option<LegacyApolloInfo> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os("APOLLO_DIR").filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(dir).join("config"));
    }
    let program_files = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    candidates.push(program_files.join("Apollo").join("config"));
    for key in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Apollo",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Apollo",
    ] {
        let icon = reg_hklm(key, "DisplayIcon");
        if !icon.is_empty() {
            let exe = PathBuf::from(icon.trim_end_matches(",0").trim_matches('"'));
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("config"));
            }
        }
    }
    let own_cfg = own_core_dir.join("config");
    for cfg in candidates {
        if !cfg.is_dir() || cfg == own_cfg {
            continue;
        }
        let state_path = cfg.join("sunshine_state.json");
        let conf_path = cfg.join("sunshine.conf");
        let has_credentials = cfg.join("credentials").join("cacert.pem").is_file();
        let paired_count = fs::read_to_string(&state_path)
            .ok()
            .and_then(|s| merge_legacy_state_json(&s).ok())
            .map_or(0, |(_, c)| c);
        let adapter_name = fs::read_to_string(&conf_path)
            .ok()
            .and_then(|c| parse_conf(&c).remove("adapter_name"))
            .unwrap_or_default();
        if has_credentials || paired_count > 0 || !adapter_name.is_empty() {
            return Some(LegacyApolloInfo {
                config_dir: cfg.to_string_lossy().to_string(),
                paired_count,
                adapter_name,
                has_credentials,
            });
        }
    }
    None
}

fn process_name(target_pid: u32) -> String {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return "未知进程".into();
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as _,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut entry);
        let mut name = "未知进程".to_string();
        while more != 0 {
            if entry.th32ProcessID == target_pid {
                name = wide_text(&entry.szExeFile);
                break;
            }
            more = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
        name
    }
}

fn find_port_owner(port: u16) -> Option<u32> {
    let mut size = 0;
    unsafe {
        GetExtendedTcpTable(null_mut(), &mut size, 0, 2, TCP_TABLE_OWNER_PID_LISTENER, 0);
        let mut data = vec![0u32; size as usize / 4 + 128];
        size = data.len() as u32 * 4;
        if GetExtendedTcpTable(
            data.as_mut_ptr().cast(),
            &mut size,
            0,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        ) != 0
        {
            return None;
        }
        let rows = data.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>();
        for i in 0..data[0] as usize {
            let row = &*rows.add(i);
            if u16::from_be(row.dwLocalPort as u16) == port
                && (row.dwLocalAddr == 0 || row.dwLocalAddr.to_ne_bytes() == [127, 0, 0, 1])
            {
                return Some(row.dwOwningPid);
            }
        }
    }
    None
}

struct TrayFind {
    pid: u32,
    hwnd: HWND,
}

unsafe extern "system" fn enum_tray_window(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
    let ctx = &mut *(lparam as *mut TrayFind);
    let mut win_pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut win_pid);
    if win_pid == ctx.pid {
        let mut buf = [0u16; 32];
        let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 && wide_text(&buf[..len as usize]) == "TRAY" {
            ctx.hwnd = hwnd;
            return 0;
        }
    }
    1
}

/// Remove the embedded core's redundant Windows notification-area icon (`class="TRAY"`, `uID=0`)
/// so only AirScreen's own tray icon is shown to the user.
pub fn suppress_core_tray(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let mut ctx = TrayFind {
        pid,
        hwnd: null_mut(),
    };
    unsafe {
        EnumWindows(
            Some(enum_tray_window),
            (&mut ctx as *mut TrayFind) as LPARAM,
        );
        if ctx.hwnd.is_null() {
            return false;
        }
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctx.hwnd;
        nid.uID = 0;
        Shell_NotifyIconW(NIM_DELETE, &nid) != 0
    }
}

fn create_kill_on_close_job() -> Res<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err("无法创建进程托管组".into());
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return Err("无法配置进程托管组策略".into());
        }
        Ok(job)
    }
}

impl CoreSupervisor {
    pub fn locate() -> Res<(PathBuf, PathBuf)> {
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("core"));
                for anc in dir.ancestors().take(5) {
                    roots.push(anc.join("core-bundle"));
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.join("core"));
            roots.push(cwd.join("core-bundle"));
        }
        for dir in roots {
            let exe = dir.join("airscreen-core.exe");
            if exe.is_file() {
                return Ok((dir, exe));
            }
        }
        Err("未找到内置串流核心（core\\airscreen-core.exe）".into())
    }

    pub fn config_path(&self, name: &str) -> PathBuf {
        self.core_dir.join("config").join(name)
    }

    pub fn read_configured_port(&self) -> u16 {
        fs::read_to_string(self.config_path("sunshine.conf"))
            .ok()
            .and_then(|raw| parse_conf(&raw).get("port")?.parse::<u16>().ok())
            .filter(|&p| (1024..=65500).contains(&p))
            .unwrap_or(47989)
    }

    pub fn read_host_name(&self) -> String {
        fs::read_to_string(self.config_path("sunshine.conf"))
            .ok()
            .and_then(|raw| parse_conf(&raw).remove("sunshine_name"))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(hostname)
    }

    pub fn read_conf_map(&self) -> BTreeMap<String, String> {
        fs::read_to_string(self.config_path("sunshine.conf"))
            .ok()
            .map(|raw| parse_conf(&raw))
            .unwrap_or_default()
    }

    pub fn write_conf_patch(&mut self, host_name: &str, adapter_name: &str, port: u16, stream_audio: bool) -> Res<bool> {
        if !(1024..=65500).contains(&port) {
            return Err("端口需在 1024 至 65500 之间".into());
        }
        let clean_host = host_name.trim();
        if clean_host.is_empty() || clean_host.chars().any(char::is_control) {
            return Err("主机名称不能为空且不能包含控制字符".into());
        }
        let cfg_dir = self.core_dir.join("config");
        fs::create_dir_all(&cfg_dir).map_err(|_| "无法创建核心配置目录")?;
        let mut map = self.read_conf_map();
        let old_host = map.get("sunshine_name").cloned().unwrap_or_default();
        let old_adapter = map.get("adapter_name").cloned().unwrap_or_default();
        let old_port = self.read_configured_port();
        let audio_changed = streams_audio(&map) != stream_audio;
        map.insert("stream_audio".into(), if stream_audio { "enabled" } else { "disabled" }.into());

        map.insert("origin_web_ui_allowed".into(), "pc".into());
        map.insert("min_log_level".into(), "info".into());
        map.insert("hide_tray_controls".into(), "enabled".into());
        map.insert("sunshine_name".into(), clean_host.to_string());
        if adapter_name.trim().is_empty() {
            map.remove("adapter_name");
        } else {
            map.insert("adapter_name".into(), adapter_name.trim().to_string());
        }
        if port == 47989 {
            map.remove("port");
        } else {
            map.insert("port".into(), port.to_string());
        }
        fs::write(self.config_path("sunshine.conf"), render_conf(&map))
            .map_err(|_| "保存核心配置失败")?;
        self.port = port;
        Ok(audio_changed || old_host != clean_host || old_adapter != adapter_name.trim() || old_port != port)
    }

    pub fn bootstrap_config(&mut self) -> Res<()> {
        let cfg_dir = self.core_dir.join("config");
        fs::create_dir_all(&cfg_dir).map_err(|_| "无法创建核心配置目录")?;

        let conf_file = cfg_dir.join("sunshine.conf");
        let existing = fs::read_to_string(&conf_file).ok();
        let preferred_adapter = if existing.is_none() {
            list_adapters(&self.core_dir).1
        } else {
            None
        };
        let rendered = ensure_default_conf(
            existing.as_deref(),
            &hostname(),
            preferred_adapter.as_deref(),
        );
        if existing.as_deref() != Some(rendered.as_str()) {
            fs::write(&conf_file, rendered).map_err(|_| "写入核心默认配置失败")?;
        }

        let apps_file = cfg_dir.join("apps.json");
        if !apps_file.is_file() {
            let src_apps = self.core_dir.join("assets").join("apps.json");
            if src_apps.is_file() {
                if let Ok(raw) = fs::read_to_string(&src_apps) {
                    if let Ok(mut doc) = serde_json::from_str::<serde_json::Value>(&raw) {
                        if let Some(arr) = doc.get_mut("apps").and_then(|v| v.as_array_mut()) {
                            for app in arr {
                                if app.get("name").and_then(|v| v.as_str()) == Some("Desktop") {
                                    app["virtual-display"] = serde_json::Value::Bool(true);
                                }
                            }
                        }
                        if let Ok(pretty) = serde_json::to_string_pretty(&doc) {
                            let _ = fs::write(&apps_file, pretty);
                        }
                    }
                }
            }
        }
        self.port = self.read_configured_port();
        Ok(())
    }

    pub fn active_mgmt_port(&self) -> u16 {
        (if self.running_port != 0 {
            self.running_port
        } else {
            self.port
        })
        .saturating_add(1)
    }

    pub fn sync_creds(&self, cred: &CoreCred) -> Res<()> {
        let state_path = self.config_path("sunshine_state.json");
        let preserved_root = match fs::read_to_string(&state_path) {
            Ok(raw) => match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(doc) => doc.get("root").cloned(),
                Err(_) => {
                    // Replace corrupt state file so Apollo's boost::property_tree::read_json succeeds.
                    let _ = fs::write(&state_path, "{}");
                    None
                }
            },
            Err(_) => None,
        };

        let mut child = Command::new(&self.exe)
            .current_dir(&self.core_dir)
            .args(["--creds", &cred.username, &cred.password])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法执行核心凭据同步")?;
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(_)) => return Err("同步核心内部凭据失败".into()),
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("同步核心内部凭据超时".into());
                }
                Ok(None) => thread::sleep(Duration::from_millis(80)),
                Err(_) => return Err("等待凭据同步进程失败".into()),
            }
        }

        // Re-attach original typed JSON `root` so Boost.PropertyTree's stringified booleans
        // never crash Apollo's nlohmann::json loader on next boot.
        let fresh_raw = fs::read_to_string(&state_path).map_err(|_| "读取同步后的凭据状态失败")?;
        let fixed = reattach_typed_root(&fresh_raw, preserved_root.as_ref())?;
        fs::write(&state_path, fixed).map_err(|_| "回写类型安全的凭据状态失败")?;
        Ok(())
    }

    fn needs_cred_sync(&self) -> bool {
        let state = self.config_path("sunshine_state.json");
        let Ok(raw) = fs::read_to_string(state) else {
            return true;
        };
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return true;
        };
        doc.get("username")
            .and_then(|v| v.as_str())
            .map_or(true, |s| s.is_empty())
    }

    fn refresh_child_alive(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            self.pid = 0;
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            _ => {
                self.child = None;
                self.pid = 0;
                self.start = 0;
                false
            }
        }
    }

    pub fn start(&mut self, cred: &CoreCred, force_creds: bool) -> Res<()> {
        if self.refresh_child_alive() {
            return Ok(());
        }
        let (dir, exe) = Self::locate()?;
        self.core_dir = dir;
        self.exe = exe;
        self.conflict_error.clear();
        self.bootstrap_config()?;

        let base_port = self.port;
        let mgmt_port = base_port.saturating_add(1);
        for p in [base_port, mgmt_port] {
            if let Some(owner) = find_port_owner(p) {
                let pname = process_name(owner);
                let msg = format!(
                    "端口 {p} 正被 {pname} (PID {owner}) 占用，请先停止旧版 Apollo 或修改端口"
                );
                self.conflict_error = msg.clone();
                return Err(msg);
            }
        }

        if force_creds || self.needs_cred_sync() {
            self.sync_creds(cred)?;
        }

        if !self.job.is_null() {
            unsafe {
                CloseHandle(self.job);
            }
            self.job = null_mut();
        }
        let job = create_kill_on_close_job()?;
        let mut child = match Command::new(&self.exe)
            .current_dir(&self.core_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => {
                unsafe { CloseHandle(job) };
                return Err("启动内置串流核心失败".into());
            }
        };

        let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
        if assigned == 0 {
            let _ = child.kill();
            let _ = child.wait();
            unsafe { CloseHandle(job) };
            return Err("无法绑定内置串流核心托管组".into());
        }

        let pid = child.id();
        self.job = job;
        self.child = Some(child);
        self.pid = pid;
        self.running_port = base_port;
        self.tray_suppressed = false;
        self.start = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);

        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            if !self.refresh_child_alive() {
                self.running_port = 0;
                return Err("内置串流核心启动后提前退出，请查看诊断日志".into());
            }
            if !self.tray_suppressed {
                self.tray_suppressed = suppress_core_tray(pid);
            }
            if find_port_owner(mgmt_port) == Some(pid) {
                // Ensure the core's redundant tray icon is removed promptly even if its tray thread finishes slightly after port bind.
                for _ in 0..10 {
                    if self.tray_suppressed {
                        break;
                    }
                    self.tray_suppressed = suppress_core_tray(pid);
                    if !self.tray_suppressed {
                        thread::sleep(Duration::from_millis(80));
                    }
                }
                if let Ok(m) = fs::metadata(self.config_path("sunshine.log")) {
                    if let Ok(created) = m.created().or_else(|_| m.modified()) {
                        if let Ok(d) = created.duration_since(UNIX_EPOCH) {
                            self.start = d.as_millis() as i64;
                        }
                    }
                }
                return Ok(());
            }
            thread::sleep(Duration::from_millis(120));
        }
        // Clean up unresponsive child so inspect() never reports a wedged process as running.
        let _ = self.stop(false);
        Err("内置串流核心启动超时，未能监听本地管理端口".into())
    }

    pub fn stop(&mut self, wait_graceful: bool) -> Res<()> {
        if !self.refresh_child_alive() {
            self.running_port = 0;
            return Ok(());
        }
        if wait_graceful {
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                if !self.refresh_child_alive() {
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !self.job.is_null() {
            unsafe {
                CloseHandle(self.job);
            }
            self.job = null_mut();
        }
        self.pid = 0;
        self.start = 0;
        self.running_port = 0;
        self.tray_suppressed = false;
        Ok(())
    }

    pub fn ensure_tray_suppressed(&mut self, force: bool) {
        if self.pid != 0 && (force || !self.tray_suppressed) {
            if suppress_core_tray(self.pid) {
                self.tray_suppressed = true;
            }
        }
    }

    pub fn is_running(&mut self) -> bool {
        self.refresh_child_alive()
    }

    pub fn inspect(&mut self, authenticated: bool) -> CoreHost {
        let running = self.refresh_child_alive();
        let bundled = self.exe.is_file() || Self::locate().is_ok();
        if !self.exe.is_file() {
            if let Ok((dir, exe)) = Self::locate() {
                self.core_dir = dir;
                self.exe = exe;
            }
        }
        self.port = self.read_configured_port();
        CoreHost {
            bundled,
            running,
            version: "0.4.7-alpha.1".into(),
            host_name: self.read_host_name(),
            port: self.port,
            mgmt_port: self.port.saturating_add(1),
            ips: ips(),
            authenticated: running && authenticated,
            conflict_error: if running {
                String::new()
            } else {
                self.conflict_error.clone()
            },
            core_dir: self.core_dir.clone(),
            exe: self.exe.clone(),
            pid: self.pid,
            start: self.start,
        }
    }

    pub fn connect_loopback(&self) -> Res<TcpStream> {
        if self.pid == 0 {
            return Err("内置串流核心未运行".into());
        }
        let mgmt_port = self.active_mgmt_port();
        let sock = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], mgmt_port)),
            Duration::from_millis(600),
        )
        .map_err(|_| "本地串流核心管理接口未响应")?;
        let client_port = sock.local_addr().map_err(|_| "连接校验失败")?.port();
        let mut size = 0;
        unsafe {
            GetExtendedTcpTable(null_mut(), &mut size, 0, 2, TCP_TABLE_OWNER_PID_ALL, 0);
            let mut data = vec![0u32; size as usize / 4 + 256];
            size = data.len() as u32 * 4;
            if GetExtendedTcpTable(
                data.as_mut_ptr().cast(),
                &mut size,
                0,
                2,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            ) == 0
            {
                let rows = data.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>();
                for i in 0..data[0] as usize {
                    let r = &*rows.add(i);
                    if r.dwLocalAddr.to_ne_bytes() == [127, 0, 0, 1]
                        && r.dwRemoteAddr == r.dwLocalAddr
                        && r.dwOwningPid == self.pid
                        && u16::from_be(r.dwLocalPort as u16) == mgmt_port
                        && u16::from_be(r.dwRemotePort as u16) == client_port
                    {
                        return Ok(sock);
                    }
                }
            }
        }
        Err("未能验证本地串流核心进程身份".into())
    }
}

pub fn reattach_typed_root(
    fresh_creds_raw: &str,
    preserved_root: Option<&serde_json::Value>,
) -> Res<String> {
    let mut doc: serde_json::Value =
        serde_json::from_str(fresh_creds_raw).map_err(|_| "凭据同步输出格式无效")?;
    let obj = doc.as_object_mut().ok_or("凭据同步输出结构无效")?;
    if let Some(root) = preserved_root {
        obj.insert("root".into(), root.clone());
    }
    serde_json::to_string_pretty(&doc).map_err(|_| "序列化凭据状态失败".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dxgi_adapters_dedupes_and_finds_attached_primary() {
        let sample = "\
====== ADAPTER =====
Device Name      : NVIDIA GeForce GTX 1650 Ti
Device Vendor ID : 0x000010DE

    ====== OUTPUT ======
    Output Name       : \\\\.\\DISPLAY4
    AttachedToDesktop : yes
    Resolution        : 2560x1440

====== ADAPTER =====
Device Name      : Intel(R) UHD Graphics
Device Vendor ID : 0x00008086

    ====== OUTPUT ======
    Output Name       : \\\\.\\DISPLAY1
    AttachedToDesktop : yes
    Resolution        : 1920x1080

====== ADAPTER =====
Device Name      : NVIDIA GeForce GTX 1650 Ti
Device Vendor ID : 0x000010DE
";
        let (list, primary) = parse_dxgi_adapters(sample);
        assert_eq!(
            list,
            vec![
                "NVIDIA GeForce GTX 1650 Ti".to_string(),
                "Intel(R) UHD Graphics".to_string()
            ]
        );
        assert_eq!(primary.as_deref(), Some("NVIDIA GeForce GTX 1650 Ti"));
    }

    #[test]
    fn audio_capture_stays_on_initial_endpoint_and_preserves_local_only_mode() {
        let fresh = parse_conf(&ensure_default_conf(None, "PC", None));
        assert!(streams_audio(&fresh));
        assert_eq!(fresh["keep_sink_default"], "disabled");
        assert_eq!(fresh["auto_capture_sink"], "disabled");
        let old = "stream_audio = disabled\nkeep_sink_default = enabled\nauto_capture_sink = enabled\n";
        let updated = parse_conf(&ensure_default_conf(Some(old), "PC", None));
        assert!(!streams_audio(&updated));
        assert_eq!(updated["keep_sink_default"], "disabled");
        assert_eq!(updated["auto_capture_sink"], "disabled");
    }

    #[test]
    fn ensure_default_conf_sets_loopback_info_and_hides_tray_controls() {
        let fresh = ensure_default_conf(None, "MY-PC", Some("NVIDIA GeForce GTX 1650 Ti"));
        let map = parse_conf(&fresh);
        assert_eq!(map.get("origin_web_ui_allowed").map(String::as_str), Some("pc"));
        assert_eq!(map.get("min_log_level").map(String::as_str), Some("info"));
        assert_eq!(map.get("hide_tray_controls").map(String::as_str), Some("enabled"));
        assert_eq!(map.get("sunshine_name").map(String::as_str), Some("MY-PC"));
        assert_eq!(
            map.get("adapter_name").map(String::as_str),
            Some("NVIDIA GeForce GTX 1650 Ti")
        );

        let updated = ensure_default_conf(
            Some("port = 48100\nadapter_name = Intel(R) UHD Graphics\nmin_log_level = debug\n"),
            "MY-PC",
            Some("NVIDIA GeForce GTX 1650 Ti"),
        );
        let map2 = parse_conf(&updated);
        assert_eq!(map2.get("port").map(String::as_str), Some("48100"));
        assert_eq!(
            map2.get("adapter_name").map(String::as_str),
            Some("Intel(R) UHD Graphics")
        );
        assert_eq!(map2.get("origin_web_ui_allowed").map(String::as_str), Some("pc"));
        assert_eq!(map2.get("min_log_level").map(String::as_str), Some("info"));
        assert_eq!(map2.get("hide_tray_controls").map(String::as_str), Some("enabled"));
    }

    #[test]
    fn merge_legacy_state_json_keeps_devices_and_strips_old_admin_creds() {
        let legacy = r#"{
            "username": "oldadmin",
            "password": "OLD_HASH_VALUE",
            "salt": "OLD_SALT",
            "root": {
                "uniqueid": "1111-2222",
                "named_devices": [
                    {"uuid": "u1", "name": "iPad", "cert": "PEM1"},
                    {"uuid": "u2", "name": "Phone", "cert": "PEM2"}
                ]
            }
        }"#;
        let (merged_raw, count) = merge_legacy_state_json(legacy).unwrap();
        assert_eq!(count, 2);
        let v: serde_json::Value = serde_json::from_str(&merged_raw).unwrap();
        assert!(v.get("username").is_none());
        assert!(v.get("password").is_none());
        assert!(v.get("salt").is_none());
        assert_eq!(v["root"]["uniqueid"], "1111-2222");
        assert_eq!(v["root"]["named_devices"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn parse_pnputil_sudovda_extracts_installed_version() {
        let sample = "\
Published Name:     oem169.inf
Original Name:      sudovda.inf
Provider Name:      SudoMaker
Class Name:         Display
Driver Version:     07/14/2025 1.10.9.289
Signer Name:        sudovda@su.mk
";
        let (ok, ver) = parse_pnputil_sudovda(sample);
        assert!(ok);
        assert_eq!(ver, "1.10.9.289");
        assert_eq!(parse_pnputil_sudovda("No matching drivers"), (false, String::new()));
    }

    #[test]
    fn migrate_legacy_dir_backs_up_existing_and_copies_certs_and_adapter() {
        let base = std::env::temp_dir().join(format!("airscreen-mig-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("legacy");
        let dst = base.join("target");
        fs::create_dir_all(src.join("credentials")).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("credentials").join("cacert.pem"), "CERT").unwrap();
        fs::write(src.join("credentials").join("cakey.pem"), "KEY").unwrap();
        fs::write(src.join("apps.json"), r#"{"apps":[]}"#).unwrap();
        fs::write(
            src.join("sunshine.conf"),
            "adapter_name = NVIDIA GeForce GTX 1650 Ti\nsunshine_name = MyHost\n",
        )
        .unwrap();
        fs::write(
            src.join("sunshine_state.json"),
            r#"{"username":"u","password":"p","salt":"s","root":{"uniqueid":"ABC","named_devices":[{"uuid":"d1","name":"iPad"}]}}"#,
        )
        .unwrap();
        fs::write(dst.join("sunshine.conf"), "origin_web_ui_allowed = pc\n").unwrap();

        let summary = migrate_legacy_dir(&src, &dst).unwrap();
        assert_eq!(summary.paired_count, 1);
        assert_eq!(summary.adapter_name, "NVIDIA GeForce GTX 1650 Ti");
        assert!(dst.join("credentials").join("cacert.pem").is_file());
        assert!(dst.join("backup-before-migrate").join("sunshine.conf").is_file());

        let new_conf = parse_conf(&fs::read_to_string(dst.join("sunshine.conf")).unwrap());
        assert_eq!(
            new_conf.get("adapter_name").map(String::as_str),
            Some("NVIDIA GeForce GTX 1650 Ti")
        );
        assert_eq!(
            new_conf.get("origin_web_ui_allowed").map(String::as_str),
            Some("pc")
        );
        let new_state: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dst.join("sunshine_state.json")).unwrap())
                .unwrap();
        assert!(new_state.get("password").is_none());
        assert_eq!(new_state["root"]["uniqueid"], "ABC");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn reattach_typed_root_preserves_booleans_after_creds_sync() {
        // Simulate Boost.PropertyTree writing stringified booleans after --creds
        let after_creds = r#"{
            "username": "airscreen",
            "password": "NEW_HASH",
            "salt": "NEW_SALT",
            "root": {
                "uniqueid": "ABC",
                "named_devices": [
                    {
                        "uuid": "d1",
                        "name": "iPad",
                        "enable_legacy_ordering": "true",
                        "allow_client_commands": "true",
                        "always_use_virtual_display": "false"
                    }
                ]
            }
        }"#;
        let original_root: serde_json::Value = serde_json::from_str(r#"{
            "uniqueid": "ABC",
            "named_devices": [
                {
                    "uuid": "d1",
                    "name": "iPad",
                    "enable_legacy_ordering": true,
                    "allow_client_commands": true,
                    "always_use_virtual_display": false
                }
            ]
        }"#).unwrap();

        let fixed = reattach_typed_root(after_creds, Some(&original_root)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&fixed).unwrap();
        assert_eq!(v["username"], "airscreen");
        assert_eq!(v["password"], "NEW_HASH");
        assert_eq!(v["salt"], "NEW_SALT");
        assert_eq!(v["root"]["named_devices"][0]["enable_legacy_ordering"], serde_json::Value::Bool(true));
        assert_eq!(v["root"]["named_devices"][0]["allow_client_commands"], serde_json::Value::Bool(true));
        assert_eq!(v["root"]["named_devices"][0]["always_use_virtual_display"], serde_json::Value::Bool(false));
    }

    #[test]
    fn migrate_legacy_dir_invalid_state_does_not_mutate_target() {
        let base = std::env::temp_dir().join(format!("airscreen-mig-invalid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("legacy");
        let dst = base.join("target");
        fs::create_dir_all(src.join("credentials")).unwrap();
        fs::create_dir_all(dst.join("credentials")).unwrap();

        fs::write(src.join("credentials").join("cacert.pem"), "LEGACY_CERT").unwrap();
        fs::write(src.join("sunshine_state.json"), "{not-valid-json").unwrap();
        fs::write(dst.join("credentials").join("cacert.pem"), "ORIGINAL_CERT").unwrap();

        assert!(migrate_legacy_dir(&src, &dst).is_err());
        assert_eq!(
            fs::read_to_string(dst.join("credentials").join("cacert.pem")).unwrap(),
            "ORIGINAL_CERT"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_firewall_rule_json_rejects_disabled_and_handles_unicode_path() {
        let exe = Path::new(r"C:\Users\示例用户\AppData\Local\AirScreen\core\airscreen-core.exe");
        let enabled_json = r#"[{"Enabled":1,"Action":2,"Direction":1,"Program":"C:\\Users\\示例用户\\AppData\\Local\\AirScreen\\core\\airscreen-core.exe"}]"#;
        let disabled_json = r#"[{"Enabled":2,"Action":2,"Direction":1,"Program":"C:\\Users\\示例用户\\AppData\\Local\\AirScreen\\core\\airscreen-core.exe"}]"#;
        assert!(parse_firewall_rule_json(enabled_json, exe));
        assert!(!parse_firewall_rule_json(disabled_json, exe));
        assert!(!parse_firewall_rule_json("[]", exe));
    }

    #[test]
    fn parse_pnputil_sudovda_handles_chinese_labels() {
        let cn = "\
发布名称:     oem169.inf
原始名称:     sudovda.inf
提供程序名称: SudoMaker
驱动程序版本: 07/14/2025 1.10.9.289
";
        assert_eq!(parse_pnputil_sudovda(cn), (true, "1.10.9.289".into()));
    }

    #[test]
    fn suppress_core_tray_returns_false_for_zero_pid() {
        assert!(!suppress_core_tray(0));
    }
}
