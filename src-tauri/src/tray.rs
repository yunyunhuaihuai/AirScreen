use crate::{dispatch, Snapshot};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle,
};

pub fn setup(a: &AppHandle) -> tauri::Result<()> {
    TrayIconBuilder::with_id("air")
        .icon(a.default_window_icon().unwrap().clone())
        .tooltip("AirScreen")
        .show_menu_on_left_click(false)
        .on_menu_event(|a, e| dispatch(a, e.id().as_ref()))
        .on_tray_icon_event(|t, e| {
            if matches!(
                e,
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                dispatch(t.app_handle(), "show")
            }
        })
        .build(a)?;
    Ok(())
}

pub fn refresh(a: &AppHandle, s: &Snapshot) -> tauri::Result<()> {
    let Some(tray) = a.tray_by_id("air") else {
        return Ok(());
    };
    let l = &s.layout;
    let h = &s.host;
    let extend = l.mode == "extend";
    let clone = l.mode == "clone";
    let title = match s.session.state.as_str() {
        "streaming" => format!("{} · 正在串流", s.session.name),
        "ready" => "虚拟屏已就绪".into(),
        "paused" => match s.session.auto_close_in_sec {
            Some(0) => "串流已暂停 · 正在释放虚拟屏".into(),
            Some(sec) => format!("串流已暂停 · {sec} 秒后释放虚拟屏"),
            None => "串流已暂停或断开".into(),
        },
        "waiting" => "等待设备连接".into(),
        "connecting" => "正在建立连接".into(),
        "missing" => "核心文件缺失".into(),
        "error" => "请检查连接".into(),
        _ => "串流核心未运行".into(),
    };
    let item =
        |id: &str, name: &str, enabled| MenuItem::with_id(a, id, name, enabled, None::<&str>);
    let menu = Menu::new(a)?;
    let sep = || PredefinedMenuItem::separator(a);
    menu.append(&item("status", &title.replace('&', "&&"), false)?)?;
    menu.append(&sep()?)?;
    menu.append(&item("show", "打开控制中心", true)?)?;
    menu.append(&item("pair", "配对新设备…", h.running && h.authenticated)?)?;
    menu.append(&sep()?)?;
    menu.append(&item("extend", "扩展显示", clone)?)?;
    menu.append(&item("clone", "复制主屏", extend)?)?;
    let target = l.mobile.and_then(|i| l.screens.get(i));
    let scale = Submenu::new(
        a,
        "调整缩放",
        extend && target.is_some_and(|d| !d.scales.is_empty()),
    )?;
    if let Some(v) = target {
        for n in &v.scales {
            scale.append(&item(&format!("dpi{n}"), &format!("{n}%"), *n != v.scale)?)?;
        }
    }
    menu.append(&scale)?;
    let side = Submenu::new(a, "屏幕位置", extend)?;
    for (id, name) in [
        ("left", "左侧"),
        ("right", "右侧"),
        ("up", "上方"),
        ("down", "下方"),
    ] {
        side.append(&item(id, name, true)?)?;
    }
    menu.append(&side)?;
    menu.append(&sep()?)?;
    menu.append(&item(
        "close_session",
        "结束当前会话",
        h.running && h.authenticated && matches!(s.session.state.as_str(), "streaming" | "paused" | "ready" | "error"),
    )?)?;
    menu.append(&item("restart", "重启串流核心…", h.running)?)?;
    menu.append(&sep()?)?;
    menu.append(&item("settings", "设置", true)?)?;
    menu.append(&item("exit", "彻底退出 AirScreen", true)?)?;
    tray.set_menu(Some(menu))?;
    tray.set_tooltip(Some(format!("AirScreen · {title}")))?;
    let icon = a.default_window_icon().unwrap();
    let mut pixels = icon.rgba().to_vec();
    let w = icon.width() as i32;
    let h_px = icon.height() as i32;
    let color = if s.session.state == "streaming" {
        [21, 205, 139, 255]
    } else if s.host.running {
        [237, 177, 62, 255]
    } else {
        [144, 155, 174, 255]
    };
    for y in h_px / 2..h_px {
        for x in w / 2..w {
            let r = (x - 4 * w / 5).pow(2) + (y - 4 * h_px / 5).pow(2);
            let i = ((y * w + x) * 4) as usize;
            if r < (w / 5).pow(2) {
                pixels[i..i + 4].copy_from_slice(if r < (w * 15 / 100).pow(2) {
                    &color
                } else {
                    &[255; 4]
                });
            }
        }
    }
    tray.set_icon(Some(Image::new_owned(pixels, w as _, h_px as _)))?;
    Ok(())
}
