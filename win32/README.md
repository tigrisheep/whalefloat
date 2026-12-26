# WhaleFloat Win32（2.2.0-preview 预览版）

macOS 版 WhaleFloat 的 Win32 适配层。这一版只交付一条链路：**托盘图标 + 跑道型（胶囊）悬浮输入框 → 新的对话**。
角色桌宠、气泡、动画、通知、分析窗口不在预览范围内。

## 用什么

- 左键单击任务栏通知区域里的 WhaleFloat 图标 → 在工作区底部居中弹出跑道型小输入框（置顶、无边框、胶囊圆角）。
- 输入内容，按 **Enter** → 把这句话作为「新的对话」写进 `~/.dsh/.whalefloat-reply.json`；DSH 侧插件
  `dsh-whalefloat-helper` 轮询到后新建一个会话，把这句话作为首条用户消息投进去。
- **Esc** 或点到别处（失焦）→ 收起；再次单击托盘图标也会收起/展开。
- 右键托盘图标 → 菜单：`新的对话（悬浮输入）` / `打开 DSH`（优先用 `~/.dsh/web.url` 的带 token 地址）/ `退出 WhaleFloat`。

> Windows 11 默认把新出现的托盘图标收进「隐藏的图标」(`^`) 里。第一次跑请点开 `^` 把鲸鱼拖到任务栏上，
> 或在「设置 → 个性化 → 任务栏 → 通知区域图标」里把它打开；之后就能直接点。

## 接口层：`src/dsh.rs`

与 macOS 版共用同一套**文件通道契约**（没有 socket、没有命名管道），所以 Win32 端不需要 DSH 提供任何新接口：

| 文件 | 方向 | 用途 |
|---|---|---|
| `~/.dsh/whalefloat.json` | 读 | `hostTarget`：`auto`（或缺失）/ `web`（npm 版 `dsh web`）/ `desktop`（桌面版） |
| `~/.dsh/web.url` | 读 | 网页版带 token 的地址（第一行），「打开 DSH」用；没有就退回 `http://127.0.0.1:3080` |
| `~/.dsh/.whalefloat-reply.json` | 写 | 「新的对话」投递单：`{seq, text, sessionId:"", newSession:true, ts, target?}` |

目标解析（`resolve_target`）：

- 设置里显式写了 `web` / `desktop` → 就写对应的 `target`（哪怕它此刻没在跑）；
- `auto` 或缺省 → 3080 端口在监听（网页版在跑）就写 `web`；否则**不写** `target` − 插件对空 `target` 的约定是「谁都认」，
  至少有一份 profile 在跑时能生效，好过写错一侧导致消息被永远忽略。

序号 `seq` 每次从磁盘现值 +1（写临时文件再替换，避免插件读到半截 JSON）。字段与 macOS 版
`NotifyBridge.writeReply` 完全一致。

公开函数（`src/dsh.rs`，纯 std，可单测）：

```rust
pub fn read_host_target(json: &str) -> Option<String>
pub fn resolve_target(setting: Option<&str>, web_up: bool) -> Option<HostTarget>
pub fn build_new_session_payload(seq: u64, text: &str, target: Option<HostTarget>, ts_ms: u128) -> String
pub fn write_new_session(paths: &DshPaths, text: &str, target: Option<HostTarget>) -> io::Result<u64>
pub fn send_new_conversation(paths: &DshPaths, text: &str) -> io::Result<(u64, Option<HostTarget>)>
```

## Win32 适配层：`src/win32.rs` + `src/main.rs`

- `src/win32.rs`：手写的 Win32 FFI（user32 / gdi32 / shell32 / kernel32，零第三方 crate，离线可构建）。
  托盘：`Shell_NotifyIconW`（`NIM_ADD/MODIFY/DELETE`，回调消息 `WM_APP+1`；资源管理器重启后靠
  `TaskbarCreated` 消息自动重挂）。窗口：`WS_POPUP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` 无边框工具窗，
  用 `CreateRoundRectRgn(…, 高度, 高度)` + `SetWindowRgn` 做成两端半圆的胶囊；内含一个标准 `EDIT`
  子控件（占位提示 `EM_SETCUEBANNER`，需要 Common Controls v6 清单，见 `whalefloat.manifest`），
  Enter/Esc 通过子类化 `EDIT` 的窗口过程拦截。
- 图标：`whalefloat.ico`（由 `docs/images/icon.png` 转出）内嵌进 exe，首次运行落到 `%TEMP%\whalefloat\` 再用 `LoadImageW` 加载。
- 环境变量 `WHALEFLOAT_DSH_DIR` 可覆盖 `~/.dsh` 目录（自测/便携用）。

## 构建与自测

```powershell
cd win32
cargo build --release            # 产物 target/release/WhaleFloatWin.exe
cargo test                       # dsh.rs 的纯逻辑单测
.\target\release\WhaleFloatWin.exe --selftest   # 无人工点击的自测，逐项 PASS/FAIL，退出码 0 才算过
```

`--selftest` 覆盖：`hostTarget` 解析与目标判定、投递单写入与序号递增/转义、内嵌图标加载、
窗口创建、隐藏初始态、EDIT 子控件存在、胶囊区域创建。

命令行：`--show`（启动就弹出输入框）、`--version`、`--help`。

## 本预览版没做的

- 只做了「新的对话」的悬浮输入；消息不是发给旧会话的（插件里 `sessionId` 非空的回复链路没有 Win32 入口）。
- 桌面版 / 网页版的运行探测只做了 3080 端口这一项；`desktop` 仅按设置值认，不主动探测桌面进程。
- 没有开机自启、没有单文件安装器、没有角色桌宠与通知气泡。
- 托盘图标被 Windows 11 收进溢出区时不会自动弹提示（首次运行可手动从 `^` 拖出来）。
