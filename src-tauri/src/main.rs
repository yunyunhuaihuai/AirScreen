#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tray;

use airscreen::{
    core_api::{ApiClient, CoreConfig, CoreConfigPatch, PairedClient},
    core_cred::{self, CoreCred},
    core_engine::{
        self, CoreHost, CoreSupervisor, DriverStatus, FirewallStatus, LegacyApolloInfo,
        MigrationSummary,
    },
    display::{self, Layout, Res},
    session::{PauseAutoRelease, PauseReleaseAction, Session, SessionTracker},
    settings::{self, Prefs},
    topology::{self, Change},
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::*},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use windows_sys::Win32::{
    Foundation::*,
    UI::{
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[derive(Default, Clone, serde::Serialize)]
pub struct Snapshot {
    pub host: CoreHost,
    pub layout: Layout,
    pub session: Session,
}

struct State {
    prefs: Mutex<Prefs>,
    cred: Mutex<CoreCred>,
    cred_path: PathBuf,
    needs_initial_creds: AtomicBool,
    self_healed_pid: Mutex<u32>,
    supervisor: Mutex<CoreSupervisor>,
    api: Mutex<ApiClient>,
    tracker: Mutex<SessionTracker>,
    pause_release: Mutex<PauseAutoRelease>,
    snapshot: Mutex<Snapshot>,
    busy: Mutex<()>,
    saving: Mutex<()>,
    conflict: Mutex<String>,
}

impl State {
    fn init() -> Self {
        let cred_path = settings::data_dir().join("core.cred");
        let (cred, newly_created) = core_cred::load_or_create(&cred_path).unwrap_or_else(|_| {
            (
                CoreCred {
                    username: "airscreen".into(),
                    password: core_cred::generate_password(),
                },
                true,
            )
        });
        Self {
            prefs: Mutex::new(Prefs::default()),
            cred: Mutex::new(cred),
            cred_path,
            needs_initial_creds: AtomicBool::new(newly_created),
            self_healed_pid: Mutex::new(0),
            supervisor: Mutex::new(CoreSupervisor::default()),
            api: Mutex::new(ApiClient::default()),
            tracker: Mutex::new(SessionTracker::default()),
            pause_release: Mutex::new(PauseAutoRelease::default()),
            snapshot: Mutex::new(Snapshot::default()),
            busy: Mutex::new(()),
            saving: Mutex::new(()),
            conflict: Mutex::new(String::new()),
        }
    }
}

static DIRTY: AtomicBool = AtomicBool::new(true);
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static TASKBAR_RESET: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn watcher(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let tb = TASKBAR_CREATED_MSG.load(Relaxed);
    if tb != 0 && msg == tb {
        TASKBAR_RESET.store(true, Release);
        DIRTY.store(true, Release);
    }
    if matches!(
        msg,
        WM_DISPLAYCHANGE | WM_DEVICECHANGE | WM_POWERBROADCAST | WM_SETTINGCHANGE | WM_DPICHANGED
    ) {
        DIRTY.store(true, Release);
    }
    DefSubclassProc(hwnd, msg, w, l)
}

fn start_core_with_auth(st: &State, force_creds: bool) -> Res<()> {
    let sync_now = force_creds || st.needs_initial_creds.swap(false, AcqRel);
    let mut sup = st.supervisor.lock().unwrap();
    let mut api = st.api.lock().unwrap();
    let mut cred = st.cred.lock().unwrap();

    sup.start(&cred, sync_now)?;
    if api.ensure_auth(&sup, &cred).is_ok() {
        settings::log("内置串流核心已启动并完成鉴权");
        return Ok(());
    }
    // Single self-heal pass: regenerate/sync creds and restart core if credentials drifted.
    settings::log("核心鉴权异常，正在重新同步内部凭据");
    let sent = api.quit_core(&sup, &cred);
    let _ = sup.stop(sent);
    if let Ok(fresh) = core_cred::regenerate(&st.cred_path) {
        *cred = fresh;
    }
    sup.start(&cred, true)?;
    api.ensure_auth(&sup, &cred)?;
    settings::log("内置串流核心已重新同步凭据并就绪");
    Ok(())
}

fn stop_core_gracefully(st: &State) -> Res<()> {
    let mut sup = st.supervisor.lock().unwrap();
    let mut api = st.api.lock().unwrap();
    let cred = st.cred.lock().unwrap();
    if sup.is_running() {
        let sent = api.quit_core(&sup, &cred);
        sup.stop(sent)?;
        settings::log("内置串流核心已停止");
    } else {
        api.clear();
    }
    Ok(())
}

fn refresh(a: &AppHandle, display_changed: bool) {
    let state = a.state::<State>();
    let prev = state.snapshot.lock().unwrap().clone();
    let layout = if display_changed || prev.layout.revision.is_empty() {
        display::query()
            .map(|g| g.layout())
            .unwrap_or_else(|warning| Layout {
                warning,
                ..Default::default()
            })
    } else {
        prev.layout.clone()
    };

    let (host, clients) = {
        let mut sup = state.supervisor.lock().unwrap();
        let mut api = state.api.lock().unwrap();
        let mut cred = state.cred.lock().unwrap();
        let running = sup.is_running();
        if running {
            let force_resuppress = TASKBAR_RESET.swap(false, AcqRel);
            sup.ensure_tray_suppressed(force_resuppress);
        }
        let mut list = if running {
            api.list_clients(&sup, &cred).ok()
        } else {
            api.clear();
            None
        };
        // Bounded runtime 401 self-heal: at most once per running core PID.
        if running && list.is_none() && api.auth_rejected() {
            let mut healed = state.self_healed_pid.lock().unwrap();
            if *healed != sup.pid {
                *healed = sup.pid;
                settings::log("检测到运行时鉴权失效，正在自动重新同步内部凭据");
                let sent = api.quit_core(&sup, &cred);
                let _ = sup.stop(sent);
                if let Ok(fresh) = core_cred::regenerate(&state.cred_path) {
                    *cred = fresh;
                }
                if sup.start(&cred, true).is_ok() && api.ensure_auth(&sup, &cred).is_ok() {
                    *healed = sup.pid;
                    list = api.list_clients(&sup, &cred).ok();
                    settings::log("运行时鉴权已自动恢复");
                }
            }
        }
        let authed = api.is_authenticated(sup.pid);
        (sup.inspect(authed), list)
    };

    let mut session = state
        .tracker
        .lock()
        .unwrap()
        .scan(&host, &layout, clients.as_deref());
    if !layout.warning.is_empty() {
        session.state = "error".into();
    }
    let delay_sec = state.prefs.lock().unwrap().auto_close_on_pause_sec;
    let eligible = host.running
        && host.authenticated
        && session.state == "paused"
        && layout.mobile.is_some()
        && layout.warning.is_empty();
    let now_ms = chrono::Local::now().timestamp_millis();
    let mut action = state
        .pause_release
        .lock()
        .unwrap()
        .evaluate(host.pid, eligible, delay_sec, now_ms);
    if action == PauseReleaseAction::TriggerNow {
        let close_res = {
            let sup = state.supervisor.lock().unwrap();
            let mut api = state.api.lock().unwrap();
            let cred = state.cred.lock().unwrap();
            api.close_active_app(&sup, &cred)
        };
        match close_res {
            Ok(()) => {
                state.pause_release.lock().unwrap().on_success();
                settings::log(if delay_sec == Some(0) {
                    "串流已暂停，已自动释放虚拟屏"
                } else {
                    "串流暂停超时，已自动释放虚拟屏"
                });
                DIRTY.store(true, Release);
                action = PauseReleaseAction::None;
            }
            Err(e) => {
                let mut pr = state.pause_release.lock().unwrap();
                pr.on_failure(now_ms);
                action = pr.evaluate(host.pid, eligible, delay_sec, now_ms);
                drop(pr);
                settings::log(&format!("自动释放虚拟屏未完成：{e}"));
            }
        }
    }
    let completed = state.pause_release.lock().unwrap().is_completed();
    airscreen::session::apply_pause_release(&mut session, &host, &layout, action, completed);
    let data = Snapshot {
        layout,
        session,
        host,
    };
    let changed = data.layout != prev.layout
        || data.session != prev.session
        || serde_json::to_value(&data.host).ok() != serde_json::to_value(&prev.host).ok();
    if changed {
        if data.session.state != prev.session.state {
            settings::log(match data.session.state.as_str() {
                "streaming" => "串流已连接",
                "waiting" => "等待设备连接",
                "paused" => "串流已断开",
                "error" => "显示或串流异常",
                "stopped" => "串流核心未运行",
                "ready" => "虚拟屏就绪",
                "missing" => "核心文件缺失",
                _ => "建立连接中",
            });
        }
        *state.snapshot.lock().unwrap() = data.clone();
        let _ = a.emit("snapshot", &data);
        if tray::refresh(a, &data).is_err() {
            settings::log("托盘更新失败");
        }
    }
}

fn show(a: &AppHandle) {
    if let Some(w) = a.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        DIRTY.store(true, Release);
    }
}

fn notify(a: &AppHandle, msg: &str) {
    show(a);
    let _ = a.emit("notice", msg);
}

pub fn dispatch(a: &AppHandle, id: &str) {
    match id {
        "show" => show(a),
        "toggle" => {
            if let Some(w) = a.get_webview_window("main") {
                if w.is_visible().unwrap_or(false) {
                    let _ = w.hide();
                } else {
                    show(a);
                }
            }
        }
        "settings" | "restart" | "pair" => {
            show(a);
            let _ = a.emit("panel", id);
        }
        "exit" => {
            let state = a.state::<State>();
            let _ = stop_core_gracefully(&state);
            a.exit(0);
        }
        _ => {
            let app = a.clone();
            let cmd = id.to_string();
            let rev = a
                .state::<State>()
                .snapshot
                .lock()
                .unwrap()
                .layout
                .revision
                .clone();
            thread::spawn(move || match perform(&app, &cmd, &rev, 0, 0) {
                Err(e) => notify(&app, &e),
                Ok(note) if !note.is_empty() => notify(&app, &note),
                _ => (),
            });
        }
    }
}

fn perform(a: &AppHandle, cmd: &str, rev: &str, x: i32, y: i32) -> Res<String> {
    let state = a.state::<State>();
    let _guard = state.busy.try_lock().map_err(|_| "正在应用上一项更改")?;
    let r = (|| -> Res<String> {
        if cmd == "refresh" {
            return Ok(String::new());
        }
        if cmd == "start" {
            start_core_with_auth(&state, false)?;
            return Ok(String::new());
        }
        if cmd == "stop" {
            stop_core_gracefully(&state)?;
            return Ok(String::new());
        }
        if cmd == "restart" {
            stop_core_gracefully(&state)?;
            start_core_with_auth(&state, false)?;
            return Ok(String::new());
        }
        if cmd == "close_session" {
            let sup = state.supervisor.lock().unwrap();
            let mut api = state.api.lock().unwrap();
            let cred = state.cred.lock().unwrap();
            api.close_active_app(&sup, &cred)?;
            return Ok("已结束当前虚拟屏会话，可在 Moonlight 重新打开 Virtual Display".into());
        }
        if cmd == "folder" {
            let dir = state.supervisor.lock().unwrap().core_dir.clone();
            if dir.is_dir() {
                core_engine::open_folder(&dir)?;
            }
            return Ok(String::new());
        }

        let mut g = display::query()?;
        let mut l = g.layout();
        if l.revision != rev && cmd != "safe" {
            return Err("屏幕已变化，请重试".into());
        }
        if !l.warning.is_empty() {
            return Err(l.warning);
        }
        let mut note = String::new();
        if cmd == "safe" && l.mode == "clone" {
            topology::apply(&g, Change::Clone(false), false)?;
            g = display::query()?;
            l = g.layout();
            note = "已恢复扩展，请确认 Moonlight 画面，必要时结束会话后重连".into();
        }
        let i = l.mobile.ok_or("未找到可控制的虚拟屏")?;
        let v = &l.screens[i];
        let p = &l.screens[l.primary.ok_or("未找到物理主屏")?];
        let change = match cmd {
            "extend" | "clone" | "mode" => {
                let mirror = if cmd == "mode" {
                    l.mode != "clone"
                } else {
                    cmd == "clone"
                };
                note = if mirror {
                    "Windows 已复制主屏。若画面未跟随，请结束会话后重连"
                } else {
                    "Windows 已扩展。如仍显示主屏，请结束会话或重启核心后重连"
                }
                .into();
                Change::Clone(mirror)
            }
            "rotate" => {
                note = "若画面或触控方向不符，请按新方向设置 Moonlight 后重连".into();
                Change::Rotate
            }
            "move" => Change::Move(x, y),
            "left" | "right" | "up" | "down" | "safe" => {
                let mut options = vec![];
                for other in std::iter::once(p).chain(
                    l.screens
                        .iter()
                        .filter(|s| s.key != v.key && s.key != p.key),
                ) {
                    let (cx, cy) = (
                        other.x + (other.width - v.width) / 2,
                        other.y + (other.height - v.height) / 2,
                    );
                    for (side, x, y) in [
                        ("right", other.x + other.width, cy),
                        ("left", other.x - v.width, cy),
                        ("down", cx, other.y + other.height),
                        ("up", cx, other.y - v.height),
                    ] {
                        if (side == cmd || cmd == "safe")
                            && topology::safe_position(&l.screens, i, x, y, v.width, v.height)
                        {
                            options.push(Change::Move(x, y));
                        }
                    }
                }
                *options
                    .first()
                    .ok_or("该方向有其他屏幕，请在画布上调整位置")?
            }
            _ if cmd.starts_with("dpi") => {
                Change::Scale(cmd[3..].parse().map_err(|_| "无效缩放值")?)
            }
            _ => return Err("不支持该操作".into()),
        };
        topology::apply(&g, change, false)?;
        Ok(note)
    })();
    if cmd != "refresh" {
        settings::log(if r.is_err() {
            "操作未完成，请核对实际状态"
        } else {
            "操作完成，已重新读取状态"
        });
    }
    refresh(a, true);
    r
}

#[tauri::command]
async fn act(app: AppHandle, cmd: String, revision: String, x: i32, y: i32) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || perform(&app, &cmd, &revision, x, y))
        .await
        .map_err(|_| "任务中断")?
}

#[tauri::command]
fn boot(s: tauri::State<State>) -> serde_json::Value {
    serde_json::json!({
        "prefs": s.prefs.lock().unwrap().clone(),
        "snapshot": s.snapshot.lock().unwrap().clone(),
        "conflict": s.conflict.lock().unwrap().clone()
    })
}

#[tauri::command]
async fn diagnostics(app: AppHandle) -> Vec<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::new();
        let st = app.state::<State>();
        let (core_dir, running) = {
            let mut sup = st.supervisor.lock().unwrap();
            (sup.core_dir.clone(), sup.is_running())
        };
        if !running && core_dir.is_dir() {
            out.extend(
                SessionTracker::previous_events(&core_dir)
                    .into_iter()
                    .rev()
                    .map(|s| format!("上次运行  {s}")),
            );
        }
        out.extend(
            std::fs::read_to_string(settings::dir().join("events.log"))
                .unwrap_or_default()
                .lines()
                .rev()
                .take(30)
                .map(str::to_owned),
        );
        out
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn save(app: AppHandle, prefs: Prefs) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<State>();
        let _saving = s.saving.try_lock().map_err(|_| "正在保存设置")?;
        let old = s.prefs.lock().unwrap().clone();
        let changed = old.shortcuts != prefs.shortcuts;
        if changed {
            if let Err(e) = settings::bind(&app, &prefs.shortcuts, dispatch) {
                let _ = settings::bind(&app, &old.shortcuts, dispatch);
                return Err(e);
            }
        }
        if let Err(e) = settings::save(&prefs, &old) {
            if changed {
                let _ = settings::bind(&app, &old.shortcuts, dispatch);
            }
            return Err(e);
        }
        if changed {
            s.conflict.lock().unwrap().clear();
        }
        let pause_delay_changed = old.auto_close_on_pause_sec != prefs.auto_close_on_pause_sec;
        *s.prefs.lock().unwrap() = prefs;
        if pause_delay_changed {
            DIRTY.store(true, Release);
        }
        Ok(())
    })
    .await
    .map_err(|_| "保存中断")?
}

#[tauri::command]
async fn core_pair(app: AppHandle, pin: String, name: String) -> Res<PairedClient> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let sup = st.supervisor.lock().unwrap();
        let mut api = st.api.lock().unwrap();
        let cred = st.cred.lock().unwrap();
        let client = api.pair_pin(&sup, &cred, &pin, &name)?;
        settings::log("已配对新移动设备");
        DIRTY.store(true, Release);
        Ok(client)
    })
    .await
    .map_err(|_| "配对请求中断")?
}

#[tauri::command]
async fn core_clients(app: AppHandle) -> Res<Vec<PairedClient>> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let sup = st.supervisor.lock().unwrap();
        let mut api = st.api.lock().unwrap();
        let cred = st.cred.lock().unwrap();
        api.list_clients(&sup, &cred)
    })
    .await
    .map_err(|_| "读取设备列表中断")?
}

#[tauri::command]
async fn core_unpair(app: AppHandle, uuid: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let sup = st.supervisor.lock().unwrap();
        let mut api = st.api.lock().unwrap();
        let cred = st.cred.lock().unwrap();
        api.unpair_client(&sup, &cred, &uuid)?;
        settings::log("已解绑一台设备");
        DIRTY.store(true, Release);
        Ok(())
    })
    .await
    .map_err(|_| "解绑请求中断")?
}

#[tauri::command]
async fn core_unpair_all(app: AppHandle) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let sup = st.supervisor.lock().unwrap();
        let mut api = st.api.lock().unwrap();
        let cred = st.cred.lock().unwrap();
        api.unpair_all(&sup, &cred)?;
        settings::log("已清空全部已配对设备");
        DIRTY.store(true, Release);
        Ok(())
    })
    .await
    .map_err(|_| "清空请求中断")?
}

#[tauri::command]
async fn core_get_config(app: AppHandle) -> Res<CoreConfig> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let sup = st.supervisor.lock().unwrap();
        let api = st.api.lock().unwrap();
        Ok(api.get_config(&sup))
    })
    .await
    .map_err(|_| "读取核心配置中断")?
}

#[tauri::command]
async fn core_save_config(app: AppHandle, patch: CoreConfigPatch) -> Res<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let (changed, was_running) = {
            let mut sup = st.supervisor.lock().unwrap();
            let was = sup.is_running();
            let ch = sup.write_conf_patch(
                &patch.host_name, &patch.adapter_name, patch.port, patch.stream_audio,
            )?;
            (ch, was)
        };
        if changed && was_running {
            stop_core_gracefully(&st)?;
            start_core_with_auth(&st, false)?;
            refresh(&app, false);
            return Ok(true);
        }
        refresh(&app, false);
        Ok(false)
    })
    .await
    .map_err(|_| "保存核心配置中断")?
}

#[tauri::command]
async fn core_close_session(app: AppHandle) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let sup = st.supervisor.lock().unwrap();
        let mut api = st.api.lock().unwrap();
        let cred = st.cred.lock().unwrap();
        api.close_active_app(&sup, &cred)?;
        DIRTY.store(true, Release);
        Ok(())
    })
    .await
    .map_err(|_| "结束会话请求中断")?
}

#[tauri::command]
async fn driver_status(app: AppHandle) -> DriverStatus {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app.state::<State>().supervisor.lock().unwrap().core_dir.clone();
        core_engine::driver_status(&dir)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn driver_install(app: AppHandle) -> Res<DriverStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app.state::<State>().supervisor.lock().unwrap().core_dir.clone();
        core_engine::install_driver(&dir)?;
        settings::log("已安装 SudoVDA 虚拟屏驱动");
        Ok(core_engine::driver_status(&dir))
    })
    .await
    .map_err(|_| "驱动安装中断")?
}

#[tauri::command]
async fn firewall_status(app: AppHandle) -> FirewallStatus {
    tauri::async_runtime::spawn_blocking(move || {
        let exe = app.state::<State>().supervisor.lock().unwrap().exe.clone();
        core_engine::firewall_status(&exe)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn firewall_allow(app: AppHandle) -> Res<FirewallStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        let exe = app.state::<State>().supervisor.lock().unwrap().exe.clone();
        core_engine::allow_firewall(&exe)?;
        settings::log("已添加局域网防火墙放行规则");
        Ok(core_engine::firewall_status(&exe))
    })
    .await
    .map_err(|_| "防火墙放行中断")?
}

#[tauri::command]
async fn legacy_detect(app: AppHandle) -> Option<LegacyApolloInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app.state::<State>().supervisor.lock().unwrap().core_dir.clone();
        core_engine::detect_legacy_apollo(&dir)
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
async fn legacy_migrate(app: AppHandle, source_dir: String) -> Res<MigrationSummary> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let _lock = st.busy.try_lock().map_err(|_| "请等待当前操作完成")?;
        let was_running = st.supervisor.lock().unwrap().is_running();
        if was_running {
            stop_core_gracefully(&st)?;
        }
        let target_cfg = st.supervisor.lock().unwrap().core_dir.join("config");
        let mut summary =
            core_engine::migrate_legacy_dir(&PathBuf::from(&source_dir), &target_cfg)?;
        // Always sync AirScreen's own DPAPI credential after migration (never reuse legacy admin password).
        if was_running || st.prefs.lock().unwrap().auto_start_core {
            start_core_with_auth(&st, true)?;
            summary.restarted = true;
        } else {
            let sup = st.supervisor.lock().unwrap();
            let cred = st.cred.lock().unwrap();
            sup.sync_creds(&cred)?;
        }
        settings::log("已从旧版 Apollo 导入配对与配置");
        refresh(&app, false);
        Ok(summary)
    })
    .await
    .map_err(|_| "迁移中断")?
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|a, _, _| show(a)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(State::init())
        .invoke_handler(tauri::generate_handler![
            boot,
            act,
            save,
            diagnostics,
            core_pair,
            core_clients,
            core_unpair,
            core_unpair_all,
            core_get_config,
            core_save_config,
            core_close_session,
            driver_status,
            driver_install,
            firewall_status,
            firewall_allow,
            legacy_detect,
            legacy_migrate,
        ])
        .setup(|app| {
            let a = app.handle().clone();
            let st = a.state::<State>();
            let p = settings::read();
            *st.prefs.lock().unwrap() = p.clone();
            tray::setup(&a)?;
            if let Err(e) = settings::bind(&a, &p.shortcuts, dispatch) {
                *st.conflict.lock().unwrap() = e;
            }
            let w = a.get_webview_window("main").unwrap();
            unsafe {
                let tb_name: Vec<u16> = "TaskbarCreated".encode_utf16().chain([0]).collect();
                TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(tb_name.as_ptr()), Relaxed);
                SetWindowSubclass(w.hwnd()?.0, Some(watcher), 1, 0);
            }
            if !p.start_minimized {
                w.show()?;
            }
            // Auto-start embedded streaming core in background if enabled.
            if p.auto_start_core {
                let boot_app = a.clone();
                thread::spawn(move || {
                    let st = boot_app.state::<State>();
                    let _guard = st.busy.lock().unwrap();
                    if let Err(e) = start_core_with_auth(&st, false) {
                        settings::log(&format!("自动启动核心未完成：{e}"));
                    }
                    drop(_guard);
                    refresh(&boot_app, true);
                });
            }
            thread::spawn(move || {
                let mut last = Instant::now();
                let mut topo = Instant::now();
                let mut interval = 0;
                loop {
                    thread::sleep(Duration::from_millis(350));
                    let dirty = DIRTY.load(Acquire);
                    if !dirty && last.elapsed().as_secs() < interval {
                        continue;
                    }
                    let state = a.state::<State>();
                    let Ok(_guard) = state.busy.try_lock() else {
                        continue;
                    };
                    let update = DIRTY.swap(false, AcqRel) || topo.elapsed().as_secs() >= 25;
                    refresh(&a, update);
                    if update {
                        topo = Instant::now();
                    }
                    interval = {
                        let snap = state.snapshot.lock().unwrap();
                        if snap.session.auto_close_in_sec.is_some() {
                            1
                        } else {
                            match snap.session.state.as_str() {
                                "connecting" => 1,
                                "streaming" | "ready" | "paused" => 3,
                                _ => 8,
                            }
                        }
                    };
                    last = Instant::now();
                }
            });
            Ok(())
        })
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } => {
                if w.state::<State>().prefs.lock().unwrap().minimize_to_tray {
                    api.prevent_close();
                    let _ = w.hide();
                } else {
                    let state = w.state::<State>();
                    let _ = stop_core_gracefully(&state);
                    w.app_handle().exit(0);
                }
            }
            WindowEvent::Resized(_) => {
                if w.is_minimized().unwrap_or(false) {
                    let _ = w.hide();
                }
            }
            WindowEvent::Focused(true) => DIRTY.store(true, Release),
            _ => (),
        })
        .build(tauri::generate_context!())
        .expect("AirScreen 初始化失败");

    app.run(|a, event| {
        if let RunEvent::Exit = event {
            let state = a.state::<State>();
            let _ = stop_core_gracefully(&state);
        }
    });
}
