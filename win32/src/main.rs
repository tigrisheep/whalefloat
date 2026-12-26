//! WhaleFloat Win32（2.2.0-preview）
//!
//! 交付边界：托盘图标 + 跑道型（胶囊）悬浮输入框的「新的对话」。
//! 角色桌宠、气泡、动画、通知等 macOS 侧能力不在本预览版内。
//!
//! 交互：
//!   · 左键单击托盘图标 → 在任务栏上方弹出跑道型小输入框（置顶、无边框、失焦自动收起）
//!   · 输入后按 Enter → 把文本以 `newSession: true` 写进 `~/.dsh/.whalefloat-reply.json`
//!     由 `dsh-whalefloat-helper` 建一个新会话并把这句话作为首条用户消息投进去
//!   · Esc → 收起；右键托盘 → 菜单（悬浮输入 / 打开 DSH / 退出）
//!
//! 自测：`WhaleFloatWin.exe --selftest`（不需要显示器交互，打印 PASS/FAIL 并给退出码）。

mod dsh;
mod win32;

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use dsh::{DshPaths, HostTarget};
use win32::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 胶囊尺寸：宽 440、高 52，圆角直径 = 高度 → 两端是半圆的「跑道型」。
const WIN_W: i32 = 440;
const WIN_H: i32 = 52;
const EDIT_ID: usize = 101;
const TRAY_ID: u32 = 1;

/// COLORREF 是 0x00BBGGRR：底 RGB(32,33,36)，字 RGB(241,243,244)。
const COLOR_BG: COLORREF = 0x0024_2120;
const COLOR_FG: COLORREF = 0x00F4_F3F1;

/// WM_APP 之上的自定义消息：托盘回调、提交输入。
const WM_TRAY: UINT = WM_APP + 1;
const WM_APP_SUBMIT: UINT = WM_APP + 2;

/// 内嵌的托盘/窗口图标（由 docs/images/icon.png 转出的 ico）。
const ICON_BYTES: &[u8] = include_bytes!("../whalefloat.ico");

static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);
static HWND_EDIT: AtomicIsize = AtomicIsize::new(0);
static PREV_EDIT_PROC: AtomicIsize = AtomicIsize::new(0);
static BG_BRUSH: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

fn as_hwnd(v: isize) -> HWND {
    v as HWND
}

fn wide_ptr(v: &[u16]) -> LPCWSTR {
    v.as_ptr()
}

// ── 图标 ────────────────────────────────────────────────────────────

/// 从内嵌 ico 字节加载图标：先落到临时目录再用 LoadImageW 读。
/// 找不到可用图标时退回系统默认图标，保证托盘始终有个像样的入口。
unsafe fn load_icon() -> HICON {
    let dir = std::env::temp_dir().join("whalefloat");
    let path = dir.join("whalefloat.ico");
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, ICON_BYTES).is_ok() {
        if let Some(p) = path.to_str() {
            let w = wide(p);
            let h = LoadImageW(
                ptr::null_mut(),
                wide_ptr(&w),
                IMAGE_ICON,
                0,
                0,
                LR_LOADFROMFILE | LR_DEFAULTSIZE,
            );
            if !h.is_null() {
                return h;
            }
        }
    }
    let h = LoadImageW(
        ptr::null_mut(),
        IDI_APPLICATION as LPCWSTR,
        IMAGE_ICON,
        0,
        0,
        LR_SHARED,
    );
    h as HICON
}

// ── 托盘 ────────────────────────────────────────────────────────────

struct TrayBuilder {
    data: NOTIFYICONDATAW,
}

impl TrayBuilder {
    unsafe fn new(hwnd: HWND) -> Self {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ID;
        Self { data }
    }
}

unsafe fn tray_add(hwnd: HWND, icon: HICON) {
    let mut t = TrayBuilder::new(hwnd);
    t.data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    t.data.uCallbackMessage = WM_TRAY;
    t.data.hIcon = icon;
    copy_wide(&mut t.data.szTip, "WhaleFloat · 单击打开悬浮输入");
    Shell_NotifyIconW(NIM_ADD, &t.data);
}

unsafe fn tray_remove(hwnd: HWND) {
    let mut t = TrayBuilder::new(hwnd);
    Shell_NotifyIconW(NIM_DELETE, &t.data);
}

/// 托盘气泡提示（提交成功/失败的回执）。用户没开通知时 Windows 会静默，不影响功能。
unsafe fn tray_balloon(hwnd: HWND, title: &str, body: &str, warn: bool) {
    let mut t = TrayBuilder::new(hwnd);
    t.data.uFlags = NIF_INFO;
    t.data.dwInfoFlags = if warn { NIIF_WARNING } else { NIIF_INFO };
    copy_wide(&mut t.data.szInfoTitle, title);
    copy_wide(&mut t.data.szInfo, body);
    Shell_NotifyIconW(NIM_MODIFY, &t.data);
}

// ── 悬浮输入框 ──────────────────────────────────────────────────────

/// 把输入框摆到工作区底部居中（任务栏上方），再显示并聚焦。
unsafe fn show_input(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 {
        ShowWindow(hwnd, SW_HIDE);
        return;
    }

    let mut wa = RECT::default();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let x = wa.left + ((wa.right - wa.left) - WIN_W) / 2;
    let y = wa.bottom - WIN_H - 72;
    SetWindowPos(hwnd, (-1isize) as HWND /* HWND_TOPMOST */, x, y, WIN_W, WIN_H, 0);

    let edit = as_hwnd(HWND_EDIT.load(Ordering::Relaxed));
    if !edit.is_null() {
        let empty = wide("");
        SetWindowTextW(edit, wide_ptr(&empty));
    }
    ShowWindow(hwnd, SW_SHOWNORMAL);
    SetForegroundWindow(hwnd);
    if !edit.is_null() {
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }
}

/// 读输入框文本（去首尾空白）。
unsafe fn read_input() -> String {
    let edit = as_hwnd(HWND_EDIT.load(Ordering::Relaxed));
    if edit.is_null() {
        return String::new();
    }
    let len = GetWindowTextLengthW(edit).max(0) as usize;
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len + 1];
    let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&buf[..n]).trim().to_string()
}

/// 回车提交：写入 DSH 通道（新的对话），成功后收起并清空。
unsafe fn submit_input(hwnd: HWND) {
    let text = read_input();
    if text.is_empty() {
        return;
    }
    let paths = DshPaths::from_env();
    match dsh::send_new_conversation(&paths, &text) {
        Ok((seq, target)) => {
            let desc = match target {
                Some(HostTarget::Web) => "网页版",
                Some(HostTarget::Desktop) => "桌面版",
                None => "自动",
            };
            tray_balloon(
                hwnd,
                "WhaleFloat",
                &format!("已发给 DSH（{}，#{}）", desc, seq),
                false,
            );
            let edit = as_hwnd(HWND_EDIT.load(Ordering::Relaxed));
            if !edit.is_null() {
                let empty = wide("");
                SetWindowTextW(edit, wide_ptr(&empty));
            }
            ShowWindow(hwnd, SW_HIDE);
        }
        Err(e) => {
            tray_balloon(
                hwnd,
                "WhaleFloat",
                &format!("没发出去：写不进 {}（{}）", paths.reply_file().display(), e),
                true,
            );
        }
    }
}

/// 编辑框子类化：拦 Enter（提交）与 Esc（收起）。
/// 单行 EDIT 没有默认按钮，回车不会转成 WM_COMMAND，只能自己接。
unsafe extern "system" fn edit_subclass(
    hwnd: HWND,
    msg: UINT,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_KEYDOWN {
        let vk = wp as u32;
        if vk == VK_RETURN {
            let parent = GetParent(hwnd);
            PostMessageW(parent, WM_APP_SUBMIT, 0, 0);
            return 0;
        }
        if vk == VK_ESCAPE {
            ShowWindow(GetParent(hwnd), SW_HIDE);
            return 0;
        }
    }
    CallWindowProcW(PREV_EDIT_PROC.load(Ordering::Relaxed), hwnd, msg, wp, lp)
}

/// 托盘右键菜单。用 TPM_RETURNCMD 同步拿结果，不绕一圈 WM_COMMAND。
unsafe fn show_tray_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let m1 = wide("新的对话（悬浮输入）");
    let m2 = wide("打开 DSH");
    let m3 = wide("退出 WhaleFloat");
    AppendMenuW(menu, MF_STRING, 1, wide_ptr(&m1));
    AppendMenuW(menu, MF_STRING, 2, wide_ptr(&m2));
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(menu, MF_STRING, 3, wide_ptr(&m3));

    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        ptr::null(),
    );
    // MSDN：TrackPopupMenu 之后 PostMessage(WM_NULL) 才能让菜单在别处点击时正确关闭。
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd {
        1 => show_input(hwnd),
        2 => open_dsh(&DshPaths::from_env()),
        3 => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

/// 打开 DSH 界面：优先用 `~/.dsh/web.url` 的带 token 地址（没有就裸 3080）。
unsafe fn open_dsh(paths: &DshPaths) {
    let url = paths.web_url();
    let op = wide("open");
    let wurl = wide(&url);
    let r = ShellExecuteW(
        ptr::null_mut(),
        wide_ptr(&op),
        wide_ptr(&wurl),
        ptr::null(),
        ptr::null(),
        SW_SHOWNORMAL,
    );
    if r <= 32 {
        // ShellExecute 失败返回值 <= 32；给个提示而不是静默。
        let main = as_hwnd(HWND_MAIN.load(Ordering::Relaxed));
        if !main.is_null() {
            tray_balloon(
                main,
                "WhaleFloat",
                &format!("打不开浏览器：{}", url),
                true,
            );
        }
    }
}

// ── 窗口 ────────────────────────────────────────────────────────────

unsafe fn create_main_window() -> HWND {
    let hinst = GetModuleHandleW(ptr::null());
    let icon = load_icon();
    TRAY_ICON.store(icon as isize, Ordering::Relaxed);

    let bg = CreateSolidBrush(COLOR_BG);
    BG_BRUSH.store(bg as isize, Ordering::Relaxed);

    let class_name = wide("WhaleFloatWin32Capsule");
    let tbd = wide("TaskbarCreated");
    TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(wide_ptr(&tbd)), Ordering::Relaxed);

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0x0003, // CS_HREDRAW | CS_VREDRAW
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW as LPCWSTR),
        hbrBackground: bg,
        lpszMenuName: ptr::null(),
        lpszClassName: wide_ptr(&class_name),
        hIconSm: icon,
    };
    if RegisterClassExW(&wc) == 0 {
        return ptr::null_mut();
    }

    let title = wide("WhaleFloat");
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        wide_ptr(&class_name),
        wide_ptr(&title),
        WS_POPUP,
        0,
        0,
        WIN_W,
        WIN_H,
        ptr::null_mut(),
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hwnd.is_null() {
        HWND_MAIN.store(hwnd as isize, Ordering::Relaxed);
    }
    hwnd
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    // 资源管理器重启后会丢托盘图标：收到 TaskbarCreated 就重新挂上。
    let tb = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    if tb != 0 && msg == tb {
        tray_add(hwnd, TRAY_ICON.load(Ordering::Relaxed) as HICON);
        return 0;
    }

    match msg {
        WM_CREATE => {
            init_controls(hwnd);
            0
        }
        WM_TRAY => {
            let ev = (lp as usize & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                show_input(hwnd);
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_tray_menu(hwnd);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wp as HDC;
            SetBkColor(hdc, COLOR_BG);
            SetTextColor(hdc, COLOR_FG);
            BG_BRUSH.load(Ordering::Relaxed) as LRESULT
        }
        WM_APP_SUBMIT => {
            submit_input(hwnd);
            0
        }
        WM_ACTIVATE => {
            // 失焦即收起：悬浮输入框不该占着屏幕等人回来。
            if (wp & 0xFFFF) == 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_DESTROY => {
            tray_remove(hwnd);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// WM_CREATE 里建子控件：无边框 EDIT + 字体 + 占位提示 + Enter/Esc 子类化，
/// 再给窗口本身套上胶囊圆角（SetWindowRgn）。
unsafe fn init_controls(hwnd: HWND) {
    let hinst = GetModuleHandleW(ptr::null());
    let edit_cls = wide("EDIT");
    let empty = wide("");
    let edit = CreateWindowExW(
        0,
        wide_ptr(&edit_cls),
        wide_ptr(&empty),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL,
        22,
        13,
        WIN_W - 44,
        26,
        hwnd,
        EDIT_ID as usize as HMENU,
        hinst,
        ptr::null_mut(),
    );
    if !edit.is_null() {
        // 微软雅黑 UI：中文界面下比默认字体清爽，也不至于缺字。
        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            0,
            0,
            CLEARTYPE_QUALITY,
            0,
            wide_ptr(&face),
        );
        if !font.is_null() {
            SendMessageW(edit, WM_SETFONT, font as WPARAM, 1);
        }
        let cue = wide("问点什么… 回车发给 DSH");
        SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as LPARAM); // 1 = 聚焦时也显示占位提示
        SendMessageW(edit, EM_SETLIMITTEXT, 4000, 0);

        let prev = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_subclass as *const () as usize as isize);
        PREV_EDIT_PROC.store(prev, Ordering::Relaxed);
        HWND_EDIT.store(edit as isize, Ordering::Relaxed);
    }

    // 胶囊：圆角椭圆宽高都取窗口高度 → 两端各是半圆。
    let rgn = CreateRoundRectRgn(0, 0, WIN_W + 1, WIN_H + 1, WIN_H, WIN_H);
    if !rgn.is_null() {
        SetWindowRgn(hwnd, rgn, 1);
    }
}

// ── 自测 ────────────────────────────────────────────────────────────

struct Checks {
    failed: i32,
}

impl Checks {
    fn ok(&mut self, name: &str, cond: bool) {
        println!("{} {}", if cond { "PASS" } else { "FAIL" }, name);
        if !cond {
            self.failed += 1;
        }
    }
}

/// 不需要人工点击的自测：数据通道（纯逻辑）+ Win32 资源与窗口创建。
/// 返回进程退出码：0 全过，非 0 为失败项数。
fn selftest() -> i32 {
    let mut c = Checks { failed: 0 };
    println!("WhaleFloat Win32 {} selftest", VERSION);

    // ① 宿主目标解析
    c.ok(
        "hostTarget web",
        dsh::read_host_target(r#"{"hostTarget":"web","x":1}"#).as_deref() == Some("web"),
    );
    c.ok("hostTarget missing", dsh::read_host_target("{}").is_none());
    c.ok(
        "resolve explicit desktop",
        dsh::resolve_target(Some("desktop"), true) == Some(HostTarget::Desktop),
    );
    c.ok(
        "resolve auto+web",
        dsh::resolve_target(Some("auto"), true) == Some(HostTarget::Web),
    );
    c.ok("resolve auto+offline", dsh::resolve_target(Some("auto"), false).is_none());

    // ② 投递单写入与序号递增（临时目录，不动真实 ~/.dsh）
    let tmp = std::env::temp_dir().join(format!("whalefloat-win-selftest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let paths = DshPaths::new(&tmp);
    let r1 = dsh::write_new_session(&paths, "你好", Some(HostTarget::Web));
    c.ok("write #1 returns seq 1", matches!(r1, Ok(1)));
    let first = std::fs::read_to_string(paths.reply_file()).unwrap_or_default();
    c.ok(
        "payload #1 carries newSession/target/text",
        first.contains("\"newSession\":true")
            && first.contains("\"target\":\"web\"")
            && first.contains("\"text\":\"你好\""),
    );
    let r2 = dsh::write_new_session(&paths, "a\"b\nc", None);
    c.ok("write #2 increments to 2", matches!(r2, Ok(2)));
    let second = std::fs::read_to_string(paths.reply_file()).unwrap_or_default();
    c.ok(
        "payload #2 escapes text and omits target",
        second.contains("\"seq\":2")
            && second.contains("\"text\":\"a\\\"b\\nc\"")
            && !second.contains("\"target\""),
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // ③ Win32 资源与窗口创建
    unsafe {
        let icon = load_icon();
        c.ok("embedded icon loads via LoadImageW", !icon.is_null());

        let hwnd = create_main_window();
        c.ok("main window creates", !hwnd.is_null());
        if !hwnd.is_null() {
            c.ok("window starts hidden", IsWindowVisible(hwnd) == 0);
            c.ok("edit child exists", HWND_EDIT.load(Ordering::Relaxed) != 0);
            DestroyWindow(hwnd);
        }

        let rgn = CreateRoundRectRgn(0, 0, WIN_W + 1, WIN_H + 1, WIN_H, WIN_H);
        c.ok("capsule region creates", !rgn.is_null());
        if !rgn.is_null() {
            DeleteObject(rgn as HGDIOBJ);
        }
    }

    println!(
        "{}",
        if c.failed == 0 {
            "SELFTEST OK".to_string()
        } else {
            format!("SELFTEST FAILED ({} checks)", c.failed)
        }
    );
    if c.failed == 0 {
        0
    } else {
        1
    }
}

fn print_help() {
    println!(
        "WhaleFloat Win32 {VERSION}\n\
         \n\
         用法：WhaleFloatWin.exe [选项]\n\
           （无参数）      常驻托盘；左键单击托盘图标弹出跑道型悬浮输入框\n\
           --selftest      跑数据通道与 Win32 窗口创建自测，打印 PASS/FAIL\n\
           --show          启动后立刻弹出悬浮输入框\n\
           --version       打印版本\n\
           --help          显示本帮助\n\
         \n\
         输入框里：Enter 发送（作为新的对话交给 DSH），Esc 或失焦收起。"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("WhaleFloatWin {}", VERSION);
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }
    if args.iter().any(|a| a == "--selftest") {
        std::process::exit(selftest());
    }

    // 单实例：托盘程序不应有第二个图标。
    unsafe {
        let name = wide("Local\\WhaleFloatWin32.SingleInstance");
        let mutex = CreateMutexW(ptr::null(), 0, wide_ptr(&name));
        if mutex.is_null() {
            eprintln!("WhaleFloatWin: 创建单实例互斥量失败");
            std::process::exit(2);
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(183) {
            // ERROR_ALREADY_EXISTS：已经有一份在跑
            println!("WhaleFloatWin 已在运行");
            return;
        }
        // 互斥量句柄 raw pointer 没有析构；保持变量存活到进程退出即可。
        let _keep_mutex = mutex;
    }

    unsafe {
        SetProcessDPIAware();
        let hwnd = create_main_window();
        if hwnd.is_null() {
            eprintln!("WhaleFloatWin: 创建窗口失败");
            std::process::exit(1);
        }
        tray_add(hwnd, TRAY_ICON.load(Ordering::Relaxed) as HICON);
        if args.iter().any(|a| a == "--show") {
            show_input(hwnd);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
