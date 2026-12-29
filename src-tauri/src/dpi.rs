//! Windows 10/11 per-source relative scale. Reject unknown ranges, never use global DPI.
use super::display::{header, Res};
use windows_sys::Win32::Devices::Display::*;
const STEPS: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];
#[repr(C)]
struct Get {
    h: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    current: i32,
    max: i32,
}
#[repr(C)]
struct Set {
    h: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    relative: i32,
}

fn decode(min: i32, current: i32, max: i32) -> Option<(u32, Vec<u32>)> {
    if !(-11..=0).contains(&min) || !(0..=11).contains(&max) || !(min..=max).contains(&current) {
        return None;
    }
    let values = STEPS.get(..=(max - min) as usize)?;
    Some((values[(current - min) as usize], values.to_vec()))
}
fn packet(s: &DISPLAYCONFIG_PATH_SOURCE_INFO) -> Option<Get> {
    let mut q = Get {
        h: header::<Get>(-3, s.adapterId, s.id),
        min: 0,
        current: 0,
        max: 0,
    };
    (unsafe { DisplayConfigGetDeviceInfo(&mut q.h) } == 0).then_some(q)
}
pub fn read(s: &DISPLAYCONFIG_PATH_SOURCE_INFO) -> (u32, Vec<u32>) {
    packet(s)
        .and_then(|q| decode(q.min, q.current, q.max))
        .unwrap_or_default()
}
pub fn apply(s: &DISPLAYCONFIG_PATH_SOURCE_INFO, value: u32) -> Res<()> {
    let get = packet(s).ok_or("Windows 无法读取此屏的缩放范围")?;
    let (_, values) = decode(get.min, get.current, get.max).ok_or("当前系统的缩放范围不受支持")?;
    let index = values
        .iter()
        .position(|x| *x == value)
        .ok_or("该屏幕不支持此缩放比例")?;
    let mut q = Set {
        h: header::<Set>(-4, s.adapterId, s.id),
        relative: index as i32 + get.min,
    };
    let code = unsafe { DisplayConfigSetDeviceInfo(&mut q.h) };
    if code != 0 {
        return Err(format!("Windows 拒绝缩放请求（{code}）"));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative() {
        assert_eq!(decode(-3, -1, 2).unwrap().0, 150);
        assert_eq!(decode(-3, 0, 2).unwrap().1.last(), Some(&225));
    }
    #[test]
    fn invalid() {
        for v in [(-4, 0, 20), (-1, 100, 2), (i32::MIN, 0, 0), (0, -1, 2)] {
            assert!(decode(v.0, v.1, v.2).is_none())
        }
    }
}
