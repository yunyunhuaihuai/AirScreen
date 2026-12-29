use super::dpi;
use serde::Serialize;
use std::{mem::size_of, ptr::null};
use windows_sys::Win32::{Devices::Display::*, Foundation::*, Graphics::Gdi::*};

pub type Res<T> = Result<T, String>;
pub type PathInfo = DISPLAYCONFIG_PATH_INFO;
#[derive(Default, Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    pub key: String,
    pub source: String,
    pub group: Option<u16>,
    pub gdi: String,
    pub name: String,
    pub adapter: String,
    pub primary: bool,
    pub mobile: bool,
    pub physical: bool,
    pub internal: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub hz: f64,
    pub rotation: i32,
    pub scale: u32,
    pub scales: Vec<u32>,
}
#[derive(Clone)]
pub struct Graph {
    pub paths: Vec<PathInfo>,
    pub modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    pub screens: Vec<Screen>,
}
#[derive(Clone, Serialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub screens: Vec<Screen>,
    pub mobile: Option<usize>,
    pub primary: Option<usize>,
    pub mode: String,
    pub warning: String,
    pub revision: String,
}
pub fn wide_text(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}
pub fn header<T>(kind: i32, luid: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size_of::<T>() as _,
        adapterId: luid,
        id,
    }
}
fn key(a: LUID, b: u32) -> String {
    format!("{:08x}{:08x}.{}", a.HighPart, a.LowPart, b)
}
pub fn virtual_mode(p: &PathInfo) -> bool {
    p.flags & DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE != 0
}
pub fn source_index(p: &PathInfo) -> usize {
    let packed = unsafe { p.sourceInfo.Anonymous.modeInfoIdx };
    (if virtual_mode(p) {
        packed >> 16
    } else {
        packed
    }) as usize
}
fn device(gdi: &str) -> (String, bool) {
    for i in 0..128 {
        let mut d = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as _,
            ..Default::default()
        };
        if unsafe { EnumDisplayDevicesW(null(), i, &mut d, 0) } == 0 {
            break;
        }
        if wide_text(&d.DeviceName) == gdi {
            return (
                wide_text(&d.DeviceString),
                d.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
            );
        }
    }
    (String::new(), false)
}
fn screen(p: &PathInfo, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Res<Screen> {
    let (s, t) = (&p.sourceInfo, &p.targetInfo);
    let item = modes
        .get(source_index(p))
        .filter(|m| {
            m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                && key(m.adapterId, m.id) == key(s.adapterId, s.id)
        })
        .ok_or("显示路径正在变化，请稍后重试")?;
    let m = unsafe { item.Anonymous.sourceMode };
    let mut sn = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    sn.header = header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        s.adapterId,
        s.id,
    );
    let mut tn = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    tn.header = header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        t.adapterId,
        t.id,
    );
    let mut an = DISPLAYCONFIG_ADAPTER_NAME::default();
    an.header = header::<DISPLAYCONFIG_ADAPTER_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME,
        t.adapterId,
        0,
    );
    unsafe {
        if DisplayConfigGetDeviceInfo(&mut tn.header) != 0
            || DisplayConfigGetDeviceInfo(&mut sn.header) != 0
        {
            return Err("无法核对显示器身份".into());
        }
        DisplayConfigGetDeviceInfo(&mut an.header);
    }
    let gdi = wide_text(&sn.viewGdiDeviceName);
    let (adapter, is_primary) = device(&gdi);
    let path = wide_text(&tn.monitorDevicePath).to_ascii_uppercase();
    let adapter_path = wide_text(&an.adapterDevicePath).to_ascii_uppercase();
    let sudo = adapter.to_lowercase().contains("sudomaker virtual display");
    let mobile = path.contains("#SMKD1CE#")
        && (sudo || adapter_path.contains("ROOT#DISPLAY#") || t.outputTechnology == 17);
    let internal = matches!(
        t.outputTechnology,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
            | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
            | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
    );
    let physical = !mobile
        && !sudo
        && t.outputTechnology != 17
        && !adapter.to_ascii_lowercase().contains("virtual display")
        && !adapter_path.contains("ROOT#DISPLAY#");
    let primary = is_primary && m.position.x == 0 && m.position.y == 0;
    let (scale, scales) = dpi::read(s);
    let (x, y) = (m.position.x, m.position.y);
    let mut dev = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let mut width = m.width as i32;
    let mut height = m.height as i32;
    if mobile
        && matches!(t.rotation, 2 | 4)
        && unsafe {
            EnumDisplaySettingsW(
                sn.viewGdiDeviceName.as_ptr(),
                ENUM_CURRENT_SETTINGS,
                &mut dev,
            )
        } != 0
    {
        width = dev.dmPelsWidth as i32;
        height = dev.dmPelsHeight as i32;
    }
    let hz = if t.refreshRate.Denominator > 0 {
        t.refreshRate.Numerator as f64 / t.refreshRate.Denominator as f64
    } else {
        0.
    };
    let group = (unsafe { s.Anonymous.modeInfoIdx } & 0xffff) as u16;
    let name = wide_text(&tn.monitorFriendlyDeviceName);
    Ok(Screen {
        key: format!("{}:{}", key(t.adapterId, t.id), path),
        source: key(s.adapterId, s.id),
        group: (virtual_mode(p) && group != 0xffff).then_some(group),
        gdi,
        name,
        adapter,
        primary,
        mobile,
        physical,
        internal,
        x,
        y,
        width,
        height,
        hz: (hz * 100.).round() / 100.,
        rotation: t.rotation,
        scale,
        scales,
    })
}
pub fn query() -> Res<Graph> {
    let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE;
    for _ in 0..4 {
        let (mut np, mut nm) = (0, 0);
        let rc = unsafe { GetDisplayConfigBufferSizes(flags, &mut np, &mut nm) };
        if rc != 0 {
            return Err(format!("无法读取显示路径（{rc}）"));
        }
        let (mut paths, mut modes) = (
            vec![PathInfo::default(); np as usize],
            vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize],
        );
        let rc = unsafe {
            QueryDisplayConfig(
                flags,
                &mut np,
                paths.as_mut_ptr(),
                &mut nm,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if rc == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if rc != 0 {
            return Err(format!("无法读取显示模式（{rc}）"));
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        let screens = paths
            .iter()
            .map(|p| screen(p, &modes))
            .collect::<Res<_>>()?;
        return Ok(Graph {
            paths,
            modes,
            screens,
        });
    }
    Err("显示器正在重新连接".into())
}
pub fn cloned(a: &Screen, b: &Screen) -> bool {
    if a.source == b.source || (a.group.is_some() && a.group == b.group) {
        return true;
    }
    // Cross-adapter clones may expose two source IDs for one desktop surface.
    let different_adapters = a.source.split('.').next() != b.source.split('.').next();
    a.x == b.x
        && a.y == b.y
        && a.width == b.width
        && a.height == b.height
        && (a.gdi == b.gdi || different_adapters)
}
impl Graph {
    pub fn layout(&self) -> Layout {
        let screens = self.screens.clone();
        let mut found = screens
            .iter()
            .enumerate()
            .filter(|(_, s)| s.mobile)
            .map(|(i, _)| i);
        let mobile = found.next();
        let primary = screens.iter().position(|s| s.physical && s.primary);
        let mut mode = "unknown";
        let mut warning = "";
        if found.next().is_some() {
            warning = "检测到多个 SudoVDA 屏幕，已暂停控制"
        } else if let Some(v) = mobile {
            if let Some(p) = primary {
                if cloned(&screens[v], &screens[p]) {
                    mode = "clone"
                } else if screens
                    .iter()
                    .enumerate()
                    .any(|(i, s)| i != v && cloned(&screens[v], s))
                {
                    warning = "副屏与其他显示器共享显示源"
                } else if screens[v].primary {
                    warning = "副屏为主显示器，已暂停调整"
                } else {
                    mode = "extend"
                }
            } else {
                warning = "未能确认物理主屏，请检查 Windows 显示设置"
            }
        }
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        format!("{screens:?}").hash(&mut hash);
        Layout {
            screens,
            mobile,
            primary,
            mode: mode.into(),
            warning: warning.into(),
            revision: format!("{:x}", hash.finish()),
        }
    }
}
