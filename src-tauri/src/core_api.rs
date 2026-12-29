use crate::{
    core_cred::CoreCred,
    core_engine::{self, CoreSupervisor},
    display::Res,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Read, Write},
    time::Duration,
};

// list (0x0100_0000) | view (0x0200_0000) | launch (0x0400_0000)
// | clipboard_set (0x0001_0000) | clipboard_read (0x0002_0000)
// | _all_inputs (0x0000_1F00: controller, touch, pen, mouse, kbd)
// Deliberately excludes server_cmd (0x0010_0000) and file transfer.
pub const WIRELESS_DISPLAY_PERMS: u32 = 0x0703_1F00;

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairedClient {
    pub uuid: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoreConfig {
    pub stream_audio: bool,
    pub host_name: String,
    pub adapter_name: String,
    pub port: u16,
    pub adapters: Vec<String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoreConfigPatch {
    pub stream_audio: bool,
    pub host_name: String,
    pub adapter_name: String,
    pub port: u16,
}

#[derive(Default)]
pub struct ApiClient {
    pid: u32,
    cookie: String,
    auth_rejected: bool,
}

pub fn valid_cookie(t: &str) -> bool {
    t.len() == 64
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!%&()=-".contains(&b))
}

pub fn validate_pin(pin: &str) -> Res<()> {
    let p = pin.trim();
    if p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err("请输入 Moonlight 显示的 4 位数字 PIN 码".into())
    }
}

pub fn clean_device_name(name: &str) -> String {
    let n = name.trim();
    if n.is_empty()
        || n.to_lowercase().starts_with("legacy moonli")
        || n.chars().any(char::is_control)
    {
        "已连接的移动设备".into()
    } else {
        n.chars().take(56).collect()
    }
}

pub fn find_new_client_uuid(before: &[PairedClient], after: &[PairedClient]) -> Option<String> {
    let known: HashSet<&str> = before.iter().map(|c| c.uuid.as_str()).collect();
    after
        .iter()
        .find(|c| !c.uuid.is_empty() && !known.contains(c.uuid.as_str()))
        .map(|c| c.uuid.clone())
}

pub fn poll_for_new_client<F>(
    before: &[PairedClient],
    attempts: usize,
    delay: Duration,
    mut fetch: F,
) -> Res<String>
where
    F: FnMut() -> Res<Vec<PairedClient>>,
{
    for i in 0..attempts.max(1) {
        let after = fetch()?;
        if let Some(uuid) = find_new_client_uuid(before, &after) {
            return Ok(uuid);
        }
        if i + 1 < attempts && !delay.is_zero() {
            std::thread::sleep(delay);
        }
    }
    Err("未能确认新配对设备（等待 Moonlight 完成握手超时），请刷新设备列表后重试".into())
}

pub fn build_client_perm_payload(uuid: &str, name: &str) -> Value {
    json!({
        "uuid": uuid,
        "name": name,
        "display_mode": "",
        "enable_legacy_ordering": true,
        "allow_client_commands": true,
        "always_use_virtual_display": false,
        "do": [],
        "undo": [],
        "perm": WIRELESS_DISPLAY_PERMS,
    })
}

fn raw_request(
    sup: &CoreSupervisor,
    route: &str,
    body: Option<&Value>,
    cookie: &str,
) -> Res<(u16, String, String)> {
    let tcp = sup.connect_loopback()?;
    let err = "内置串流核心本地 HTTPS 通信失败";
    let timeout = Some(Duration::from_secs(4));
    tcp.set_read_timeout(timeout).map_err(|_| err)?;
    tcp.set_write_timeout(timeout).map_err(|_| err)?;
    // Self-signed TLS pinned to our managed child PID on 127.0.0.1 via GetExtendedTcpTable.
    let mut stream = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|_| err)?
        .connect("localhost", tcp)
        .map_err(|_| err)?;
    let method = if body.is_some() { "POST" } else { "GET" };
    let msg = body.map(Value::to_string).unwrap_or_default();
    let auth = if cookie.is_empty() {
        String::new()
    } else {
        format!("Cookie: auth={cookie}\r\n")
    };
    let port = sup.active_mgmt_port();
    write!(
        stream,
        "{method} {route} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{msg}",
        msg.len()
    )
    .map_err(|_| err)?;
    let mut buf = Vec::new();
    let mut block = [0u8; 4096];
    while buf.len() < 1024 * 1024 {
        match stream.read(&mut block) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&block[..n]),
        }
        if let Some(k) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let length = String::from_utf8_lossy(&buf[..k]).lines().find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("content-length:")?
                    .trim()
                    .parse::<usize>()
                    .ok()
            });
            if length.is_some_and(|len| buf.len() >= k + 4 + len) {
                break;
            }
        }
    }
    let reply = String::from_utf8(buf).map_err(|_| err)?;
    let (header, content) = reply.split_once("\r\n\r\n").ok_or(err)?;
    let status = header
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or(err)?;
    Ok((status, header.into(), content.into()))
}

impl ApiClient {
    pub fn is_authenticated(&self, pid: u32) -> bool {
        pid != 0 && self.pid == pid && !self.cookie.is_empty()
    }

    pub fn auth_rejected(&self) -> bool {
        self.auth_rejected
    }

    pub fn clear(&mut self) {
        self.cookie.clear();
        self.pid = 0;
        self.auth_rejected = false;
    }

    pub fn login(&mut self, sup: &CoreSupervisor, cred: &CoreCred) -> Res<()> {
        if sup.pid == 0 {
            return Err("内置串流核心未运行".into());
        }
        let body = json!({
            "username": cred.username,
            "password": cred.password,
        });
        let (status, headers, _) = raw_request(sup, "/api/login", Some(&body), "")?;
        if status != 200 {
            self.cookie.clear();
            self.pid = 0;
            self.auth_rejected = status == 401;
            return Err(format!("内部核心鉴权失败（HTTP {status}）"));
        }
        let cookie = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .find_map(|(_, v)| v.trim().strip_prefix("auth=")?.split(';').next())
            .filter(|t| valid_cookie(t))
            .ok_or("核心未返回有效会话 Cookie")?;
        self.pid = sup.pid;
        self.cookie = cookie.to_string();
        self.auth_rejected = false;
        Ok(())
    }

    pub fn ensure_auth(&mut self, sup: &CoreSupervisor, cred: &CoreCred) -> Res<()> {
        if self.is_authenticated(sup.pid) {
            return Ok(());
        }
        self.login(sup, cred)
    }

    fn authed_json(
        &mut self,
        sup: &CoreSupervisor,
        cred: &CoreCred,
        route: &str,
        body: Option<&Value>,
    ) -> Res<Value> {
        self.ensure_auth(sup, cred)?;
        let (status, _, content) = raw_request(sup, route, body, &self.cookie)?;
        let content = if status == 401 {
            self.clear();
            self.login(sup, cred)?;
            let (status2, _, content2) = raw_request(sup, route, body, &self.cookie)?;
            if status2 != 200 {
                return Err(format!("核心接口返回异常状态（HTTP {status2}）"));
            }
            content2
        } else if status != 200 {
            return Err(format!("核心接口返回异常状态（HTTP {status}）"));
        } else {
            content
        };
        serde_json::from_str(&content).map_err(|_| "解析核心接口响应失败".into())
    }

    pub fn list_clients(
        &mut self,
        sup: &CoreSupervisor,
        cred: &CoreCred,
    ) -> Res<Vec<PairedClient>> {
        let j = self.authed_json(sup, cred, "/api/clients/list", None)?;
        if j["status"] != true {
            return Err("读取已配对设备列表失败".into());
        }
        let mut out = Vec::new();
        if let Some(arr) = j["named_certs"].as_array() {
            for item in arr {
                let uuid = item["uuid"].as_str().unwrap_or("").trim().to_string();
                if uuid.is_empty() {
                    continue;
                }
                let raw_name = item["name"].as_str().unwrap_or("");
                let name = if raw_name.trim().is_empty()
                    || raw_name.to_lowercase().starts_with("legacy moonli")
                {
                    "已配对的移动设备".into()
                } else {
                    raw_name.trim().chars().take(56).collect()
                };
                out.push(PairedClient {
                    uuid,
                    name,
                    connected: item["connected"] == true,
                });
            }
        }
        Ok(out)
    }

    pub fn pair_pin(
        &mut self,
        sup: &CoreSupervisor,
        cred: &CoreCred,
        pin: &str,
        name: &str,
    ) -> Res<PairedClient> {
        validate_pin(pin)?;
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Err("请填写有效的设备名称".into());
        }
        let clean_name: String = trimmed.chars().take(56).collect();
        let before = self.list_clients(sup, cred)?;
        let res = self.authed_json(
            sup,
            cred,
            "/api/pin",
            Some(&json!({ "pin": pin.trim(), "name": clean_name })),
        )?;
        if res["status"] != true {
            return Err("PIN 码无效或已超时，请在 Moonlight 重新发起配对".into());
        }
        // Moonlight completes 3 additional pairing handshakes after /api/pin returns.
        // Poll until Apollo registers the new client UUID so we can grant WIRELESS_DISPLAY_PERMS.
        let uuid = poll_for_new_client(&before, 30, Duration::from_millis(150), || {
            self.list_clients(sup, cred)
        })?;
        let update_payload = build_client_perm_payload(&uuid, &clean_name);
        let updated = self.authed_json(sup, cred, "/api/clients/update", Some(&update_payload))?;
        if updated["status"] != true {
            return Err("设备已配对，但写入默认副屏权限失败，请解绑后重试".into());
        }
        Ok(PairedClient {
            uuid,
            name: clean_name,
            connected: false,
        })
    }

    pub fn unpair_client(
        &mut self,
        sup: &CoreSupervisor,
        cred: &CoreCred,
        uuid: &str,
    ) -> Res<()> {
        if uuid.trim().is_empty() {
            return Err("设备标识无效".into());
        }
        let j = self.authed_json(
            sup,
            cred,
            "/api/clients/unpair",
            Some(&json!({ "uuid": uuid.trim() })),
        )?;
        if j["status"] == true {
            Ok(())
        } else {
            Err("解绑设备失败".into())
        }
    }

    pub fn unpair_all(&mut self, sup: &CoreSupervisor, cred: &CoreCred) -> Res<()> {
        let j = self.authed_json(sup, cred, "/api/clients/unpair-all", Some(&json!({})))?;
        if j["status"] == true {
            Ok(())
        } else {
            Err("清空已配对设备失败".into())
        }
    }

    pub fn get_config(&self, sup: &CoreSupervisor) -> CoreConfig {
        let map = sup.read_conf_map();
        let (adapters, _) = core_engine::list_adapters(&sup.core_dir);
        CoreConfig {
            stream_audio: core_engine::streams_audio(&map),
            host_name: map
                .get("sunshine_name")
                .cloned()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(core_engine::hostname),
            adapter_name: map.get("adapter_name").cloned().unwrap_or_default(),
            port: sup.read_configured_port(),
            adapters,
        }
    }

    pub fn close_active_app(&mut self, sup: &CoreSupervisor, cred: &CoreCred) -> Res<()> {
        let j = self.authed_json(sup, cred, "/api/apps/close", Some(&json!({})))?;
        if j["status"] == true {
            Ok(())
        } else {
            Err("未能结束当前虚拟屏会话".into())
        }
    }

    pub fn quit_core(&mut self, sup: &CoreSupervisor, cred: &CoreCred) -> bool {
        if sup.pid == 0 {
            self.clear();
            return false;
        }
        let _ = self.ensure_auth(sup, cred);
        let sent = if !self.cookie.is_empty() {
            raw_request(sup, "/api/quit", Some(&json!({})), &self.cookie).is_ok()
        } else {
            false
        };
        self.clear();
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_alphabet_matches_apollo() {
        assert!(valid_cookie(&("a".repeat(57) + "!%&()=-")));
        assert!(!valid_cookie(&("a".repeat(62) + "\r\n")));
    }

    #[test]
    fn validate_pin_requires_four_ascii_digits() {
        assert!(validate_pin("1234").is_ok());
        assert!(validate_pin("0000").is_ok());
        for bad in ["", "123", "12345", "12a4", "１２３４"] {
            assert!(validate_pin(bad).is_err(), "expected err for {bad}");
        }
    }

    #[test]
    fn find_new_client_uuid_detects_second_paired_device() {
        let before = vec![PairedClient {
            uuid: "u-old".into(),
            name: "Legacy iPad".into(),
            connected: false,
        }];
        let after = vec![
            before[0].clone(),
            PairedClient {
                uuid: "u-new".into(),
                name: "OnePlus 13".into(),
                connected: false,
            },
        ];
        assert_eq!(
            find_new_client_uuid(&before, &after).as_deref(),
            Some("u-new")
        );
        assert_eq!(find_new_client_uuid(&before, &before), None);
    }

    #[test]
    fn build_client_perm_payload_grants_wireless_display_without_server_cmd() {
        let body = build_client_perm_payload("u-new", "OnePlus 13");
        assert_eq!(body["uuid"], "u-new");
        assert_eq!(body["name"], "OnePlus 13");
        let perm = body["perm"].as_u64().unwrap() as u32;
        assert_eq!(perm, WIRELESS_DISPLAY_PERMS);
        assert_eq!(perm & 0x0010_0000, 0, "must NOT grant server_cmd");
        assert_ne!(perm & 0x0400_0000, 0, "must grant launch");
        assert_eq!(perm & 0x0000_1F00, 0x0000_1F00, "must grant all inputs");
    }

    #[test]
    fn poll_for_new_client_waits_across_handshake_rounds_and_errors_on_timeout() {
        let before = vec![PairedClient {
            uuid: "u-old".into(),
            name: "Legacy".into(),
            connected: false,
        }];
        let mut calls = 0usize;
        let found = poll_for_new_client(&before, 5, Duration::from_millis(0), || {
            calls += 1;
            if calls < 3 {
                Ok(before.clone())
            } else {
                Ok(vec![
                    before[0].clone(),
                    PairedClient {
                        uuid: "u-second".into(),
                        name: "iPad".into(),
                        connected: false,
                    },
                ])
            }
        })
        .unwrap();
        assert_eq!(found, "u-second");
        assert_eq!(calls, 3);

        let err = poll_for_new_client(&before, 3, Duration::from_millis(0), || Ok(before.clone()));
        assert!(err.is_err());
    }
}
