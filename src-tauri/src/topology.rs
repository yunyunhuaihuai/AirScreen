use super::{display::*, dpi};
use std::{thread::sleep, time::Duration};
use windows_sys::Win32::Devices::Display::*;
#[derive(Debug, Clone, Copy)]
pub enum Change {
    Scale(u32),
    Move(i32, i32),
    Rotate,
    Clone(bool),
}
#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> Graph {
        let main = Screen {
            key: "main".into(),
            source: "gpu.1".into(),
            gdi: "main".into(),
            physical: true,
            primary: true,
            width: 2560,
            height: 1440,
            ..Default::default()
        };
        let v = Screen {
            key: "v".into(),
            source: "sudo.1".into(),
            gdi: "mobile".into(),
            mobile: true,
            width: 2360,
            height: 1640,
            x: 200,
            y: 1440,
            ..Default::default()
        };
        Graph {
            screens: vec![main, v],
            paths: vec![],
            modes: vec![],
        }
    }
    #[test]
    fn reachability() {
        let g = pair();
        assert!(safe_position(&g.screens, 1, -2360, 20, 2360, 1640));
        assert!(!safe_position(&g.screens, 1, -2359, 20, 2360, 1640));
        assert!(!safe_position(&g.screens, 1, 2500, 1440, 2360, 1640));
        assert!(!safe_position(&g.screens, 1, 0, 2000, 2360, 1640));
    }
    #[test]
    fn identity_and_ambiguity() {
        let mut g = pair();
        assert_eq!(g.layout().mode, "extend");
        g.screens[0].group = Some(3);
        g.screens[1].group = Some(3);
        assert_eq!(g.layout().mode, "clone");
        g.screens.push(g.screens[1].clone());
        assert_eq!(g.layout().mode, "unknown")
    }
    #[test]
    fn multi_adapter_clone() {
        let mut g = pair();
        let m = &mut g.screens[1];
        m.x = 0;
        m.y = 0;
        m.width = 2560;
        m.height = 1440;
        assert_eq!(g.layout().mode, "clone");
        g.screens[1].y = 1440;
        assert_eq!(g.layout().mode, "extend")
    }
}
pub fn safe_position(screens: &[Screen], v: usize, x: i32, y: i32, w: i32, h: i32) -> bool {
    if !(-32000..=32000).contains(&x) || !(-32000..=32000).contains(&y) {
        return false;
    }
    let mut touch = false;
    for (i, s) in screens.iter().enumerate() {
        if i == v {
            continue;
        }
        let dx = (x + w).min(s.x + s.width) - x.max(s.x);
        let dy = (y + h).min(s.y + s.height) - y.max(s.y);
        if dx > 0 && dy > 0 {
            return false;
        }
        touch |= (dx == 0 && dy >= 96) || (dy == 0 && dx >= 96);
    }
    touch
}
fn write(g: &Graph, flags: u32) -> i32 {
    unsafe {
        SetDisplayConfig(
            g.paths.len() as _,
            g.paths.as_ptr(),
            g.modes.len() as _,
            if g.modes.is_empty() {
                std::ptr::null()
            } else {
                g.modes.as_ptr()
            },
            flags | SDC_VIRTUAL_MODE_AWARE,
        )
    }
}
fn supplied(g: &Graph, extra: u32, validate: bool) -> Res<()> {
    let f = SDC_USE_SUPPLIED_DISPLAY_CONFIG | extra;
    let rc = write(g, f | SDC_VALIDATE);
    if rc != 0 {
        return Err(format!("Windows 无法验证此布局（{rc}）"));
    }
    if !validate {
        let rc = write(g, f | SDC_APPLY | SDC_SAVE_TO_DATABASE);
        if rc != 0 {
            return Err(format!("Windows 无法应用此布局（{rc}）"));
        }
    }
    Ok(())
}
fn switch(g: &mut Graph, v: usize, p: usize, mirror: bool, validate: bool) -> Res<()> {
    if !g.paths.iter().all(virtual_mode) {
        return Err("驱动不支持按路径修改复制关系".into());
    }
    if mirror {
        // Ask only the virtual path to adopt the physical desktop surface.
        // Unconstrained best-mode clone changed the real 2560x1440 primary.
        let vi = source_index(&g.paths[v]);
        let pi = source_index(&g.paths[p]);
        let mut fixed = g.clone();
        fixed.modes[vi].Anonymous.sourceMode = unsafe { g.modes[pi].Anonymous.sourceMode };
        fixed.paths[v].targetInfo.Anonymous.modeInfoIdx = u32::MAX;
        fixed.paths[v].targetInfo.scaling = DISPLAYCONFIG_SCALING_ASPECTRATIOCENTEREDMAX;
        fixed.paths[v].targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
        return supplied(&fixed, 0, validate);
    }
    let mut groups = Vec::new();
    for (i, s) in g.screens.iter().enumerate() {
        let first = g
            .screens
            .iter()
            .enumerate()
            .position(|(j, t)| j != v && cloned(s, t))
            .unwrap_or(i);
        groups.push(first);
    }
    groups[v] = v;
    g.modes.clear();
    for (i, path) in g.paths.iter_mut().enumerate() {
        path.sourceInfo.Anonymous.modeInfoIdx = 0xffff0000 | groups[i] as u32;
        path.targetInfo.Anonymous.modeInfoIdx = u32::MAX;
    }
    let f = SDC_TOPOLOGY_SUPPLIED | SDC_ALLOW_PATH_ORDER_CHANGES;
    if write(g, f | SDC_VALIDATE) == 0 && (validate || write(g, f | SDC_APPLY) == 0) {
        return Ok(());
    }
    supplied(g, SDC_ALLOW_CHANGES, validate)
}
fn rest_same(before: &Graph, after: &Graph, v: usize) -> bool {
    before.screens.len() == after.screens.len()
        && before.screens.iter().enumerate().all(|(i, s)| {
            i == v
                || after.screens.iter().any(|a| {
                    a.key == s.key
                        && a.primary == s.primary
                        && a.x == s.x
                        && a.y == s.y
                        && a.width == s.width
                        && a.height == s.height
                        && (a.hz - s.hz).abs() < 0.25
                        && a.rotation == s.rotation
                        && a.scale == s.scale
                })
        })
}
pub fn restore(g: &Graph) -> Res<()> {
    let now = query()?;
    if g.screens.len() != now.screens.len()
        || g.screens
            .iter()
            .any(|s| !now.screens.iter().any(|a| s.key == a.key))
    {
        return Err("设备已变化，已停止回退".into());
    }
    supplied(g, 0, false)
}
pub fn apply(original: &Graph, c: Change, validate: bool) -> Res<()> {
    let l = original.layout();
    if !l.warning.is_empty() {
        return Err(l.warning);
    }
    let v = l.mobile.ok_or("副屏未连接")?;
    let p = l.primary.ok_or("无法确认主屏")?;
    let mut g = original.clone();
    let s = &original.screens[v];
    if l.mode != "extend" && !matches!(c, Change::Clone(_)) {
        return Err("复制模式共享主屏设置".into());
    }
    if query()?.layout().revision != l.revision {
        return Err("布局已更新，请重试".into());
    }
    let idx = source_index(&g.paths[v]);
    match c {
        Change::Scale(n) => {
            if !validate {
                dpi::apply(&g.paths[v].sourceInfo, n)?;
            }
        }
        Change::Clone(m) => {
            if (l.mode == "clone") == m {
                return Ok(());
            }
            switch(&mut g, v, p, m, validate)?;
        }
        Change::Move(..) | Change::Rotate => {
            let (mut x, mut y) = if let Change::Move(x, y) = c {
                (x, y)
            } else {
                (s.x, s.y)
            };
            let m = unsafe { &mut g.modes[idx].Anonymous.sourceMode };
            if matches!(c, Change::Rotate) {
                let r = &mut g.paths[v].targetInfo.rotation;
                *r = if *r == 1 || *r == 3 { 2 } else { 1 };
                // CCD source dimensions can remain unrotated on SudoVDA. Start from the
                // GDI desktop dimensions so the reverse transition also works.
                m.width = s.height as u32;
                m.height = s.width as u32;
                x = s.x;
                y = s.y;
                for a in &l.screens {
                    if a.key != s.key {
                        if s.x + s.width == a.x {
                            x = a.x - m.width as i32
                        }
                        if s.y + s.height == a.y {
                            y = a.y - m.height as i32
                        }
                    }
                }
                g.paths[v].targetInfo.Anonymous.modeInfoIdx = u32::MAX;
            }
            let (width, height) = if matches!(c, Change::Rotate) {
                (s.height, s.width)
            } else {
                (s.width, s.height)
            };
            if !safe_position(&l.screens, v, x, y, width, height) {
                return Err("此位置与其他屏幕重叠或没有相连边缘".into());
            }
            m.position.x = x;
            m.position.y = y;
            if matches!(c, Change::Rotate) {
                use windows_sys::Win32::Graphics::Gdi::*;
                let name = s.gdi.encode_utf16().chain([0]).collect::<Vec<_>>();
                let mut mode = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                unsafe {
                    if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
                        return Err("无法读取方向".into());
                    }
                    mode.dmFields =
                        DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT | DM_POSITION;
                    mode.Anonymous1.Anonymous2.dmDisplayOrientation =
                        (g.paths[v].targetInfo.rotation - 1) as u32;
                    mode.Anonymous1.Anonymous2.dmPosition = m.position;
                    mode.dmPelsWidth = m.width;
                    mode.dmPelsHeight = m.height;
                    for f in [CDS_TEST, CDS_UPDATEREGISTRY] {
                        let rc = ChangeDisplaySettingsExW(
                            name.as_ptr(),
                            &mode,
                            std::ptr::null_mut(),
                            f,
                            std::ptr::null(),
                        );
                        if rc != 0 {
                            return Err(format!(
                                "此方向不可用（{rc}），请在 Moonlight 更换方向后重连"
                            ));
                        }
                        if validate {
                            break;
                        }
                    }
                }
            } else {
                supplied(&g, 0, validate)?;
            }
        }
    }
    if validate {
        return Ok(());
    }
    for _ in 0..8 {
        sleep(Duration::from_millis(175));
        if let Ok(a) = query() {
            let Some(t) = a.screens.iter().find(|t| t.key == s.key) else {
                continue;
            };
            let ok = match c {
                Change::Scale(n) => {
                    t.scale == n
                        && t.width == s.width
                        && t.height == s.height
                        && t.x == s.x
                        && t.y == s.y
                        && t.hz == s.hz
                }
                Change::Move(x, y) => {
                    t.x == x
                        && t.y == y
                        && t.width == s.width
                        && t.height == s.height
                        && t.hz == s.hz
                        && t.scale == s.scale
                }
                Change::Rotate => {
                    t.width == s.height && t.height == s.width && t.rotation != s.rotation
                }
                Change::Clone(m) => a.layout().mode == if m { "clone" } else { "extend" },
            };
            if ok && rest_same(original, &a, v) {
                return Ok(());
            }
        }
    }
    let recovered = if matches!(c, Change::Scale(_)) {
        query().and_then(|now| {
            let i = now.layout().mobile.ok_or("副屏已断开")?;
            if now.screens[i].key != s.key || now.layout().mode != "extend" {
                return Err("设备变化".into());
            }
            dpi::apply(&now.paths[i].sourceInfo, s.scale)
        })
    } else {
        restore(original)
    };
    if recovered.is_ok()
        && (0..6).any(|_| {
            sleep(Duration::from_millis(200));
            query().is_ok_and(|actual| {
                rest_same(original, &actual, v)
                    && actual.screens.iter().any(|now| {
                        now.key == s.key
                            && now.x == s.x
                            && now.y == s.y
                            && now.width == s.width
                            && now.height == s.height
                            && now.rotation == s.rotation
                            && now.scale == s.scale
                            && now.hz == s.hz
                    })
                    && actual.layout().mode == l.mode
            })
        })
    {
        Err("实际布局或其他屏幕参数不符，已恢复原设置".into())
    } else {
        Err("设置未确认，回退失败。请检查系统显示设置，必要时重连 Moonlight".into())
    }
}
