//! 与平台无关的 DSH 文件通道适配（接口层）。
//!
//! WhaleFloat 的各个进程之间不直接通信，只通过 `~/.dsh/` 下的 JSON 文件：
//!
//! ```text
//!   ~/.dsh/whalefloat.json          设置（hostTarget: auto / web / desktop）
//!   ~/.dsh/.whalefloat-reply.json   发给 DSH 的消息（本文件负责写）
//!   ~/.dsh/web.url                  网页版（npm 版 dsh web）的带 token 地址
//! ```
//!
//! `dsh-whalefloat-helper` 插件的 poller 每 700ms 读一次 reply 文件：
//! 只有当 `target` 与它自己的 profile 一致（或没写 target）时才消费。
//! 所以「新的对话」在这里就等价于：把 `newSession: true` + 首条文本
//! 以递增的 `seq` 写进 `.whalefloat-reply.json`。
//!
//! 这里全部是纯 std 代码，可以脱离 Win32 单测（`cargo test` 或 `--selftest`）。

use std::fs;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 当前该由哪个 DSH 宿主（哪份插件 profile）来消费消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTarget {
    /// 网页版（npm 版 `dsh web`），固定 3080 端口，profile 名为 `web`。
    Web,
    /// 桌面版（DeepSeek Harness 桌面应用），profile 名为 `desktop`。
    Desktop,
}

impl HostTarget {
    /// 写进 reply JSON 的 `target` 字段；插件按 profile 名对暗号。
    pub fn plugin_target(self) -> &'static str {
        match self {
            HostTarget::Web => "web",
            HostTarget::Desktop => "desktop",
        }
    }

    /// 从设置字符串解析；`auto` 与未知值返回 `None`（交给探测）。
    pub fn from_setting(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web" => Some(HostTarget::Web),
            "desktop" => Some(HostTarget::Desktop),
            _ => None,
        }
    }
}

/// `~/.dsh/` 下的文件位置。测试/自测可用 `DshPaths::new` 指向临时目录。
#[derive(Debug, Clone)]
pub struct DshPaths {
    pub dir: PathBuf,
}

impl DshPaths {
    /// 运行时定位：优先环境变量 `WHALEFLOAT_DSH_DIR`（自测/便携用），
    /// 否则 `%USERPROFILE%\.dsh`（回退 `$HOME/.dsh`）。
    pub fn from_env() -> Self {
        if let Ok(v) = std::env::var("WHALEFLOAT_DSH_DIR") {
            if !v.trim().is_empty() {
                return Self::new(v);
            }
        }
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(home.join(".dsh"))
    }

    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn config_file(&self) -> PathBuf {
        self.dir.join("whalefloat.json")
    }

    pub fn reply_file(&self) -> PathBuf {
        self.dir.join(".whalefloat-reply.json")
    }

    pub fn web_url_file(&self) -> PathBuf {
        self.dir.join("web.url")
    }

    /// 网页版界面地址：`web.url` 第一行（带 token），没有就退回裸端口。
    pub fn web_url(&self) -> String {
        if let Ok(text) = fs::read_to_string(self.web_url_file()) {
            if let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) {
                if line.starts_with("http://") || line.starts_with("https://") {
                    return line.to_string();
                }
            }
        }
        "http://127.0.0.1:3080".to_string()
    }
}

/// 从 `whalefloat.json` 文本里取 `hostTarget` 字符串值。
///
/// 只认一个顶层字符串字段，不引入 JSON 依赖：设置文件是 WhaleFloat 自己写的，
/// 结构固定，取第一个 `"hostTarget"` 后的字符串即可。
pub fn read_host_target(json: &str) -> Option<String> {
    let key = "\"hostTarget\"";
    let at = json.find(key)?;
    let rest = &json[at + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let mut chars = after.chars();
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for c in chars {
        if escaped {
            out.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

/// 读设置里的 hostTarget：`None` / `auto` / `web` / `desktop`。
pub fn load_host_target_setting(paths: &DshPaths) -> Option<String> {
    fs::read_to_string(paths.config_file())
        .ok()
        .and_then(|s| read_host_target(&s))
}

/// 网页版是否在 3080 端口上监听（npm 版 `dsh web` 的固定端口）。
pub fn web_listening() -> bool {
    web_listening_at(3080)
}

fn web_listening_at(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

/// 决定这条「新的对话」写不写 `target`、写哪一个。
///
/// 规则与 macOS 版 `HostTarget.preferredTarget()` 对齐，但做了 Win32 侧简化：
/// - 用户显式选过 `web` / `desktop` → 就写它（哪怕此刻没在跑）；
/// - `auto` 或缺省 → 3080 在听就写 `web`；否则不写 `target`
///   （插件对空 target 的约定是「谁都认」，至少有一份 profile 在跑时能生效，
///   好过写错一侧导致消息被永远忽略）。
pub fn resolve_target(setting: Option<&str>, web_up: bool) -> Option<HostTarget> {
    match setting.map(|s| s.trim().to_ascii_lowercase()) {
        Some(ref s) if s == "web" => Some(HostTarget::Web),
        Some(ref s) if s == "desktop" => Some(HostTarget::Desktop),
        _ => {
            if web_up {
                Some(HostTarget::Web)
            } else {
                None
            }
        }
    }
}

/// 解析已有 reply 文件里的 `seq`（找不到按 0）。必须从磁盘现值递增：
/// 插件记着自己处理到哪，比它小的序号会被直接丢弃。
pub fn read_seq(json: &str) -> u64 {
    let key = "\"seq\"";
    let Some(at) = json.find(key) else { return 0 };
    let rest = &json[at + key.len()..];
    let Some(colon) = rest.find(':') else { return 0 };
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().unwrap_or(0)
}

/// JSON 字符串转义（只覆盖 JSON 必需的最小集合）。
pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 拼「新的对话」的投递单。字段与 macOS 版 `NotifyBridge.writeReply` 一致。
pub fn build_new_session_payload(
    seq: u64,
    text: &str,
    target: Option<HostTarget>,
    ts_ms: u128,
) -> String {
    let mut s = format!(
        "{{\"seq\":{},\"text\":\"{}\",\"sessionId\":\"\",\"newSession\":true,\"ts\":{}",
        seq,
        json_escape(text),
        ts_ms
    );
    if let Some(t) = target {
        s.push_str(&format!(",\"target\":\"{}\"", t.plugin_target()));
    }
    s.push('}');
    s
}

/// 把一条「新的对话」写进 DSH 通道，返回递增后的序号。
///
/// 先写临时文件再替换，避免插件两次轮询之间读到半截 JSON。
pub fn write_new_session(
    paths: &DshPaths,
    text: &str,
    target: Option<HostTarget>,
) -> io::Result<u64> {
    fs::create_dir_all(&paths.dir)?;
    let existing = fs::read_to_string(paths.reply_file()).unwrap_or_default();
    let seq = read_seq(&existing).saturating_add(1);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let payload = build_new_session_payload(seq, text, target, ts);

    let dest = paths.reply_file();
    let tmp = paths.dir.join(format!(".whalefloat-reply.{}.tmp", std::process::id()));
    fs::write(&tmp, payload.as_bytes())?;
    match fs::rename(&tmp, &dest) {
        Ok(()) => Ok(seq),
        Err(_) => {
            // Windows 上目标存在时 rename 可能失败（取决于实现），退回直接覆写。
            let r = fs::write(&dest, payload.as_bytes());
            let _ = fs::remove_file(&tmp);
            r.map(|_| seq)
        }
    }
}

/// 运行时一站式：读设置 → 探测 → 写文件。
pub fn send_new_conversation(paths: &DshPaths, text: &str) -> io::Result<(u64, Option<HostTarget>)> {
    let setting = load_host_target_setting(paths);
    let target = resolve_target(setting.as_deref(), web_listening());
    let seq = write_new_session(paths, text, target)?;
    Ok((seq, target))
}

/// 便捷函数：写文件前先确保目录路径存在。
pub fn reply_file_exists(paths: &DshPaths) -> bool {
    Path::new(&paths.reply_file()).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seq_increments_from_disk_value() {
        let dir = std::env::temp_dir().join(format!("whalefloat-dsh-test-{}", std::process::id()));
        let paths = DshPaths::new(&dir);
        let _ = fs::remove_dir_all(&dir);

        let seq1 = write_new_session(&paths, "你好", Some(HostTarget::Web)).unwrap();
        assert_eq!(seq1, 1);
        let first = fs::read_to_string(paths.reply_file()).unwrap();
        assert!(first.contains("\"seq\":1"));
        assert!(first.contains("\"newSession\":true"));
        assert!(first.contains("\"target\":\"web\""));

        let seq2 = write_new_session(&paths, "继续", None).unwrap();
        assert_eq!(seq2, 2);
        let second = fs::read_to_string(paths.reply_file()).unwrap();
        assert!(second.contains("\"seq\":2"));
        assert!(!second.contains("\"target\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn escapes_text() {
        let payload = build_new_session_payload(7, "a\"b\\c\nd", None, 123);
        assert!(payload.contains("\"text\":\"a\\\"b\\\\c\\nd\""));
        assert!(payload.contains("\"ts\":123"));
        assert!(payload.contains("\"sessionId\":\"\""));
    }

    #[test]
    fn reads_host_target() {
        let json = r#"{ "hostTarget" : "web", "bubbleOn": true }"#;
        assert_eq!(read_host_target(json).as_deref(), Some("web"));
        assert_eq!(read_host_target("{}"), None);
        assert_eq!(read_host_target(r#"{"hostTarget":"desktop"}"#).as_deref(), Some("desktop"));
    }

    #[test]
    fn target_resolution() {
        assert_eq!(resolve_target(Some("web"), false), Some(HostTarget::Web));
        assert_eq!(resolve_target(Some("desktop"), true), Some(HostTarget::Desktop));
        assert_eq!(resolve_target(Some("auto"), true), Some(HostTarget::Web));
        assert_eq!(resolve_target(Some("auto"), false), None);
        assert_eq!(resolve_target(None, true), Some(HostTarget::Web));
        assert_eq!(resolve_target(None, false), None);
    }

    #[test]
    fn seq_parse_ignores_other_numbers() {
        assert_eq!(read_seq(r#"{"seq": 42, "ts": 999}"#), 42);
        assert_eq!(read_seq(""), 0);
    }
}
