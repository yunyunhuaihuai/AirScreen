use crate::{
    core_api::{clean_device_name, PairedClient},
    core_engine::CoreHost,
    display::Layout,
};
use chrono::{Local, NaiveDateTime};
use serde::Serialize;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

#[derive(Default, Clone, Serialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub state: String,
    pub name: String,
    pub hint: String,
    pub offer_restart: bool,
    pub offer_close_session: bool,
    pub auto_close_in_sec: Option<u32>,
    pub evidence: String,
    pub events: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReleaseAction {
    None,
    Countdown(u32),
    TriggerNow,
    Failed,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct PauseAutoRelease {
    pid: u32,
    paused_since_ms: Option<i64>,
    attempts: u8,
    next_retry_ms: i64,
    completed: bool,
    failed: bool,
}

impl PauseAutoRelease {
    pub fn is_completed(&self) -> bool {
        self.completed
    }

    pub fn evaluate(
        &mut self,
        pid: u32,
        eligible: bool,
        delay_sec: Option<u32>,
        now_ms: i64,
    ) -> PauseReleaseAction {
        if self.pid != pid {
            *self = Self {
                pid,
                ..Default::default()
            };
        }
        if !eligible {
            *self = Self {
                pid,
                ..Default::default()
            };
            return PauseReleaseAction::None;
        }
        let Some(delay) = delay_sec else {
            self.paused_since_ms = None;
            self.attempts = 0;
            self.next_retry_ms = 0;
            self.failed = false;
            self.completed = false;
            return PauseReleaseAction::None;
        };
        if self.completed {
            return PauseReleaseAction::None;
        }
        if self.failed {
            return PauseReleaseAction::Failed;
        }
        let since = *self.paused_since_ms.get_or_insert(now_ms);
        let deadline_ms = since
            .saturating_add(i64::from(delay) * 1000)
            .max(self.next_retry_ms);
        if now_ms >= deadline_ms {
            PauseReleaseAction::TriggerNow
        } else {
            let rem = ((deadline_ms - now_ms) as u64).div_ceil(1000).max(1) as u32;
            PauseReleaseAction::Countdown(rem)
        }
    }

    pub fn on_success(&mut self) {
        self.completed = true;
        self.failed = false;
    }

    pub fn on_failure(&mut self, now_ms: i64) {
        self.attempts = self.attempts.saturating_add(1);
        if self.attempts >= 2 {
            self.failed = true;
        } else {
            self.next_retry_ms = now_ms.saturating_add(5_000);
        }
    }
}

pub fn apply_pause_release(
    session: &mut Session,
    host: &CoreHost,
    layout: &Layout,
    action: PauseReleaseAction,
    completed: bool,
) {
    if !(host.running
        && session.state == "paused"
        && layout.mobile.is_some()
        && session.hint.is_empty())
    {
        return;
    }
    match action {
        PauseReleaseAction::Countdown(sec) => {
            session.auto_close_in_sec = Some(sec);
            session.offer_close_session = host.authenticated;
            session.hint = format!("串流已暂停，将在 {sec} 秒后自动释放虚拟屏");
        }
        PauseReleaseAction::TriggerNow => {
            session.auto_close_in_sec = Some(0);
            session.offer_close_session = host.authenticated;
            session.hint = "串流已暂停，正在自动释放虚拟屏…".into();
        }
        PauseReleaseAction::Failed => {
            session.auto_close_in_sec = None;
            session.offer_close_session = host.authenticated;
            session.offer_restart = true;
            session.hint = "自动释放虚拟屏失败，请手动释放或重启核心".into();
        }
        PauseReleaseAction::None => {
            session.auto_close_in_sec = None;
            session.offer_close_session = host.authenticated;
            session.hint = if completed {
                "正在释放虚拟屏…".into()
            } else {
                "串流已暂停，虚拟屏仍处于扩展状态".into()
            };
        }
    }
}

#[derive(Default)]
pub struct SessionTracker {
    pid: u32,
    offset: u64,
    partial: String,
    live: bool,
    paused: bool,
    requested: i64,
    name: String,
    capture: Option<(i32, i32)>,
    failures: u32,
    events: Vec<String>,
    ended_at: i64,
}

impl SessionTracker {
    pub fn ingest_line(&mut self, line: &str, start: i64) {
        if !line.starts_with('[') {
            return;
        }
        let Some(date) = line
            .get(1..24)
            .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.3f").ok())
            .and_then(|n| n.and_local_timezone(Local).earliest())
        else {
            return;
        };
        let time = date.timestamp_millis();
        if time < start - 1000 {
            return;
        }
        let Some((_, msg)) = line.split_once("]: ") else {
            return;
        };
        let event = if let Some(r) = msg.strip_prefix("Info: Display mode for client [") {
            let Some((name, _)) = r.split_once(']') else {
                return;
            };
            self.requested = time;
            self.capture = None;
            self.ended_at = 0;
            self.name = clean_device_name(name);
            self.paused = false;
            self.failures = 0;
            "客户端请求显示"
        } else if msg.starts_with("Info: Virtual Display created at ") {
            self.ended_at = 0;
            "虚拟屏已创建"
        } else if msg.starts_with("Info: Virtual Display removed successfully") {
            self.ended_at = time;
            self.capture = None;
            self.failures = 0;
            self.live = false;
            self.paused = true;
            "虚拟屏已释放"
        } else if msg.trim() == "Info: CLIENT CONNECTED" {
            self.live = true;
            self.ended_at = 0;
            self.paused = false;
            self.failures = 0;
            "串流已连接"
        } else if msg.trim() == "Info: CLIENT DISCONNECTED"
            || msg.starts_with("Info: Session pausing for app")
        {
            self.live = false;
            self.paused = true;
            "串流已断开"
        } else if msg.starts_with("Info: Configuration UI available") {
            "内置核心已就绪"
        } else if let Some(x) = msg.strip_prefix("Info: Desktop resolution [") {
            self.capture = x
                .split(']')
                .next()
                .and_then(|s| s.split_once('x'))
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            self.failures = 0;
            return;
        } else if msg.starts_with("Error: ") && msg.contains("mode not supported") && self.live {
            self.failures = self.failures.saturating_add(1);
            if self.failures != 12 {
                return;
            }
            "编码器连续报错"
        } else {
            return;
        };
        self.events
            .push(format!("{}  {event}", date.format("%H:%M:%S")));
        if self.events.len() > 16 {
            self.events.remove(0);
        }
    }

    pub fn previous_events(core_dir: &Path) -> Vec<String> {
        let mut tracker = Self::default();
        tracker.update_log(&core_dir.join("config").join("sunshine.log"), 0);
        tracker.events
    }

    fn update_log(&mut self, path: &Path, start: i64) {
        let Ok(mut file) = File::open(path) else {
            return;
        };
        let Ok(len) = file.seek(SeekFrom::End(0)) else {
            return;
        };
        if len < self.offset {
            *self = Self {
                pid: self.pid,
                ..Default::default()
            };
        }
        if len == self.offset {
            return;
        }
        let offset = self.offset.max(len.saturating_sub(4 * 1024 * 1024));
        if file.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut buf = vec![];
        if file.take(len - offset).read_to_end(&mut buf).is_err() {
            return;
        }
        self.offset = offset + buf.len() as u64;
        let mut lines = std::mem::take(&mut self.partial);
        lines.push_str(&String::from_utf8_lossy(&buf));
        if !lines.ends_with('\n') {
            self.partial = lines.split_off(lines.rfind('\n').map_or(0, |p| p + 1));
            self.partial
                .truncate(self.partial.floor_char_boundary(4096));
        }
        for l in lines.lines() {
            self.ingest_line(l, start);
        }
    }

    pub fn scan(
        &mut self,
        h: &CoreHost,
        l: &Layout,
        clients: Option<&[PairedClient]>,
    ) -> Session {
        if self.pid != h.pid {
            *self = Self {
                pid: h.pid,
                ..Default::default()
            };
        }
        let v = l.mobile.and_then(|i| l.screens.get(i));
        let mut out = Session::default();

        let code = if !h.bundled {
            "missing"
        } else if !h.conflict_error.is_empty() && !h.running {
            "error"
        } else if !h.running {
            "stopped"
        } else {
            self.update_log(&h.core_dir.join("config").join("sunshine.log"), h.start);
            let online: Option<Vec<String>> = clients.map(|list| {
                list.iter()
                    .filter(|c| c.connected)
                    .map(|c| clean_device_name(&c.name))
                    .collect()
            });
            let live = online.as_ref().map_or(self.live, |names| !names.is_empty());
            out.evidence = if h.authenticated {
                "内置核心接口"
            } else {
                "内置核心运行日志"
            }
            .into();
            out.events = self.events.clone();
            if live {
                out.name = match online.as_deref() {
                    Some([n]) => n.clone(),
                    Some(_) => "已连接的移动设备".into(),
                    None => clean_device_name(&self.name),
                };
                if self.failures >= 12 {
                    "error"
                } else {
                    "streaming"
                }
            } else if v.is_none()
                && self.ended_at > 0
                && Local::now().timestamp_millis() - self.ended_at > 12000
            {
                "waiting"
            } else if self.paused || online.is_some() && self.live {
                "paused"
            } else if Local::now().timestamp_millis() - self.requested < 18000 {
                "connecting"
            } else if v.is_some() {
                "ready"
            } else if Local::now().timestamp_millis() - h.start < 4000 {
                "connecting"
            } else {
                "waiting"
            }
        };

        out.state = code.into();
        if !l.warning.is_empty() {
            out.hint = l.warning.clone();
        } else if !h.conflict_error.is_empty() && !h.running {
            out.hint = h.conflict_error.clone();
        } else if h.running
            && (matches!(code, "streaming" | "error") || (code == "paused" && v.is_some()))
        {
            let issue = if self.failures >= 12 {
                Some("编码器连续报错")
            } else if let (Some(screen), Some(size)) = (v, self.capture) {
                if code == "streaming"
                    && l.mode == "extend"
                    && size != (screen.width, screen.height)
                {
                    let matches_primary = l
                        .primary
                        .and_then(|i| l.screens.get(i))
                        .is_some_and(|s| size == (s.width, s.height));
                    Some(if matches_primary {
                        "串流可能仍在传主屏"
                    } else {
                        "采集尺寸与副屏不符"
                    })
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(reason) = issue {
                out.offer_restart = true;
                out.offer_close_session = h.authenticated;
                out.hint = reason.into();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_conflict_surfaces_error_state_and_hint() {
        let mut t = SessionTracker::default();
        let h = CoreHost {
            bundled: true,
            running: false,
            conflict_error: "端口 47990 正被 sunshine.exe 占用".into(),
            ..Default::default()
        };
        let s = t.scan(&h, &Layout::default(), None);
        assert_eq!(s.state, "error");
        assert!(s.hint.contains("47990"));
        assert!(!s.offer_restart);
        assert!(!s.offer_close_session);
    }

    #[test]
    fn capture_mismatch_and_encode_failure_offer_both_close_session_and_restart() {
        let mut t = SessionTracker::default();
        let h = CoreHost {
            bundled: true,
            running: true,
            authenticated: true,
            pid: 42,
            ..Default::default()
        };
        let mut l = Layout {
            mode: "extend".into(),
            mobile: Some(1),
            primary: Some(0),
            screens: [(2560, 1440), (2360, 1640)]
                .into_iter()
                .map(|(width, height)| crate::display::Screen {
                    width,
                    height,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let online = vec![PairedClient {
            uuid: "u1".into(),
            name: "iPad Pro".into(),
            connected: true,
        }];
        // First scan initializes tracker pid so subsequent ingest_line events stay attached.
        let _ = t.scan(&h, &l, Some(&online));
        t.ingest_line("[2026-12-17 12:06:34.500]: Info: CLIENT CONNECTED", 0);
        t.ingest_line(
            "[2026-12-17 12:06:34.600]: Info: Desktop resolution [2560x1440]",
            0,
        );
        let stale = t.scan(&h, &l, Some(&online));
        assert_eq!(stale.state, "streaming");
        assert_eq!(stale.name, "iPad Pro");
        assert!(stale.offer_restart);
        assert!(stale.offer_close_session);
        assert!(stale.hint.contains("主屏"));

        l.mode = "clone".into();
        let cloned = t.scan(&h, &l, Some(&online));
        assert!(!cloned.offer_restart);
        assert!(!cloned.offer_close_session);

        // Encoding failure after 12 errors
        l.mode = "extend".into();
        t.ingest_line(
            "[2026-12-17 12:06:35.000]: Info: Desktop resolution [2360x1640]",
            0,
        );
        for _ in 0..12 {
            t.ingest_line(
                "[2026-12-17 12:06:35.500]: Error: quicksync: h264_qsv mode not supported",
                0,
            );
        }
        let err = t.scan(&h, &l, Some(&online));
        assert_eq!(err.state, "error");
        assert!(err.offer_restart);
        assert!(err.offer_close_session);
    }

    #[test]
    fn live_process_transitions_match_apollo_log_events() {
        let mut t = SessionTracker::default();
        let mut h = CoreHost {
            bundled: true,
            running: true,
            pid: 99,
            ..Default::default()
        };
        let mut l = Layout::default();
        assert_eq!(t.scan(&h, &l, None).state, "waiting");
        l.screens.push(crate::display::Screen::default());
        l.mobile = Some(0);
        assert_eq!(t.scan(&h, &l, None).state, "ready");
        t.ingest_line("[2026-12-17 10:22:16.119]: Info: Display mode for client [Legacy Moonlight Client] requested to [2360x1640x60]", 0);
        t.ingest_line("[2026-12-17 10:22:24.419]: Info: CLIENT CONNECTED", 0);
        let live = t.scan(&h, &l, None);
        assert_eq!(live.state, "streaming");
        assert_eq!(live.name, "已连接的移动设备");
        t.ingest_line("[2026-12-17 10:22:26.419]: Info: CLIENT DISCONNECTED", 0);
        assert_eq!(t.scan(&h, &l, None).state, "paused");
        h.pid = 100;
        assert_eq!(t.scan(&h, &l, None).state, "ready");
    }

    #[test]
    fn pause_auto_release_countdown_cancel_pid_and_retry() {
        let mut pr = PauseAutoRelease::default();
        // Countdown progression for 10s grace period
        assert_eq!(
            pr.evaluate(10, true, Some(10), 1_000),
            PauseReleaseAction::Countdown(10)
        );
        assert_eq!(
            pr.evaluate(10, true, Some(10), 5_100),
            PauseReleaseAction::Countdown(6)
        );
        assert_eq!(
            pr.evaluate(10, true, Some(10), 10_200),
            PauseReleaseAction::Countdown(1)
        );
        assert_eq!(
            pr.evaluate(10, true, Some(10), 11_000),
            PauseReleaseAction::TriggerNow
        );

        // Cancel on reconnect (eligible = false)
        assert_eq!(
            pr.evaluate(10, false, Some(10), 11_500),
            PauseReleaseAction::None
        );
        assert_eq!(
            pr.evaluate(10, true, Some(10), 20_000),
            PauseReleaseAction::Countdown(10)
        );

        // Reset on PID change
        assert_eq!(
            pr.evaluate(11, true, Some(10), 25_000),
            PauseReleaseAction::Countdown(10)
        );

        // Immediate mode (0s) triggers right away
        assert_eq!(
            pr.evaluate(11, true, Some(0), 25_000),
            PauseReleaseAction::TriggerNow
        );

        // Disabled mode (None) clears countdown and sets manual hint
        let h = CoreHost {
            running: true,
            authenticated: true,
            pid: 11,
            ..Default::default()
        };
        let l = Layout {
            mobile: Some(0),
            screens: vec![crate::display::Screen::default()],
            ..Default::default()
        };
        let action_off = pr.evaluate(11, true, None, 25_000);
        assert_eq!(action_off, PauseReleaseAction::None);
        let mut s_off = Session {
            state: "paused".into(),
            ..Default::default()
        };
        apply_pause_release(&mut s_off, &h, &l, action_off, pr.is_completed());
        assert_eq!(s_off.auto_close_in_sec, None);
        assert!(s_off.offer_close_session);
        assert!(!s_off.offer_restart);
        assert!(s_off.hint.contains("手动") || s_off.hint.contains("扩展状态"));

        // on_success prevents re-trigger until eligible resets
        assert_eq!(
            pr.evaluate(11, true, Some(0), 26_000),
            PauseReleaseAction::TriggerNow
        );
        pr.on_success();
        assert!(pr.is_completed());
        assert_eq!(
            pr.evaluate(11, true, Some(0), 27_000),
            PauseReleaseAction::None
        );
        assert_eq!(
            pr.evaluate(11, false, Some(0), 28_000),
            PauseReleaseAction::None
        );
        assert!(!pr.is_completed());

        // on_failure retries once after 5s then transitions to Failed with offer_restart
        assert_eq!(
            pr.evaluate(11, true, Some(0), 30_000),
            PauseReleaseAction::TriggerNow
        );
        pr.on_failure(30_000);
        assert_eq!(
            pr.evaluate(11, true, Some(0), 31_000),
            PauseReleaseAction::Countdown(4)
        );
        assert_eq!(
            pr.evaluate(11, true, Some(0), 35_000),
            PauseReleaseAction::TriggerNow
        );
        pr.on_failure(35_000);
        let failed_action = pr.evaluate(11, true, Some(0), 40_000);
        assert_eq!(failed_action, PauseReleaseAction::Failed);
        let mut s_fail = Session {
            state: "paused".into(),
            ..Default::default()
        };
        apply_pause_release(&mut s_fail, &h, &l, failed_action, pr.is_completed());
        assert_eq!(s_fail.auto_close_in_sec, None);
        assert!(s_fail.offer_close_session);
        assert!(s_fail.offer_restart);
        assert!(s_fail.hint.contains("失败"));
    }
}
