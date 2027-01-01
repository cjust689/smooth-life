//! Win32 + DWM Acrylic + Direct2D desktop widget application runtime,
//! directory live-watcher, system tray icon/menu, gentle reminders, and background update/compat checks.

use crate::render::{paint_panel, panel_size, TextEngine};
use crate::state::{Action, DataProblem, RectF, Tab, WidgetState, PROJECT_DROP, PROJECT_HOLD};
use crate::updater;
use crate::winutil::{self, wide};
use smooth_life_core::compat::{LayerMode, SmoothCompat, ThemePref, WidgetSettings};
use smooth_life_core::life::{Added, LifeData, LifeReminder, ProjectStatus};
use smooth_life_core::store;
use smooth_life_core::theme::Palette;
use smooth_life_core::update::ReleaseInfo;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient, ValidateRect};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_MODIFIED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_V,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowRect,
    KillTimer, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, EVENT_SYSTEM_FOREGROUND, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOP,
    HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, WINDOWPOS, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_TIMER,
    WM_WINDOWPOSCHANGING, WNDCLASSW, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;

pub const WINDOW_CLASS: &str = "SmoothLifeDesktopWidget";

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_RELOAD: u32 = WM_APP + 2;
const WM_APP_UPDATE: u32 = WM_APP + 3;
const WM_APP_COMPAT: u32 = WM_APP + 4;
const WM_APP_FOREGROUND: u32 = WM_APP + 5;

const TIMER_MINUTE: usize = 1;
const TIMER_DROP: usize = 2;
const TIMER_RELOAD_DEBOUNCE: usize = 3;

const IDM_SHOW: usize = 1001;
const IDM_LAYER_DESKTOP: usize = 1002;
const IDM_LAYER_TOP: usize = 1003;
const IDM_STRICT_PAUSE: usize = 1004;
const IDM_RESET_POS: usize = 1005;
const IDM_CHECK_UPDATE: usize = 1006;
const IDM_OPEN_LIFE: usize = 1007;
const IDM_QUIT: usize = 1008;

/// `DWM_SYSTEMBACKDROP_TYPE::DWMSBT_TRANSIENTWINDOW` (Acrylic glass backdrop on Windows 11 22H2+).
const DWMSBT_TRANSIENTWINDOW: u32 = 3;

#[derive(Default)]
struct SharedAsync {
    latest_release: Option<std::result::Result<Option<ReleaseInfo>, String>>,
    smooth_compat: Option<SmoothCompat>,
}

struct Runtime {
    hwnd: HWND,
    d2d: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    text: TextEngine,
    st: WidgetState,
    life_path: PathBuf,
    settings_path: PathBuf,
    dpi: f32,
    dragging: Option<(i32, i32, i32, i32)>,
    pressed_hit: Option<usize>,
    tracking_leave: bool,
    async_box: Arc<Mutex<SharedAsync>>,
    /// Whether `st.life` came from the file, or from there being none yet. Only then may it be written back.
    life_known: bool,
    visible: bool,
    allow_activate: bool,
}

thread_local! {
    static APP: RefCell<Option<Runtime>> = const { RefCell::new(None) };
    static HOOK_HWND: RefCell<HWND> = RefCell::new(HWND::default());
    /// Whether the panel belongs behind the other windows. Kept apart from `APP` so that it can always be read.
    static AT_BOTTOM: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on the widget. Windows calls back into the window while another call is still running, for example
/// when the panel resizes or hides itself. Such a nested call is skipped: taking the state twice would end the
/// program.
fn with_app<R>(f: impl FnOnce(&mut Runtime) -> R) -> Option<R> {
    APP.with(|c| {
        let mut app = c.try_borrow_mut().ok()?;
        let rt = app.as_mut()?;
        let out = f(rt);
        rt.note_layer();
        Some(out)
    })
}

/// Sends `WM_CLOSE` to any running `SmoothLifeDesktopWidget` instance.
pub fn quit_existing() -> bool {
    unsafe {
        let cls = wide(WINDOW_CLASS);
        if let Ok(hwnd) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                return true;
            }
        }
    }
    false
}

pub fn run_widget() -> Result<()> {
    updater::cleanup_old_binary();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // If an instance is already running, bring it to attention and exit cleanly.
    unsafe {
        let cls = wide(WINDOW_CLASS);
        if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
            if !existing.0.is_null() {
                let _ = ShowWindow(existing, SW_SHOWNOACTIVATE);
                return Ok(());
            }
        }
    }

    let life_path = winutil::life_json_path();
    let settings_path = winutil::settings_toml_path();
    let settings = WidgetSettings::load(&settings_path);
    let (life, life_known) = match store::read(&life_path) {
        Ok(found) => (found.unwrap_or_default(), true),
        Err(_) => (LifeData::default(), false),
    };
    let smooth_ver = winutil::detect_smooth_version();
    let compat = SmoothCompat::evaluate(smooth_ver);
    let palette = resolve_palette(&settings, &compat);
    let autostart = winutil::autostart_enabled();
    let now = winutil::local_now();
    let mut st = WidgetState::new(life, settings, palette, compat, autostart, now);
    if !life_known {
        st.data_problem = Some(DataProblem::Unreadable);
    }

    let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let text = TextEngine::new()?;

    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None)?.into() };
    let cls_w = wide(WINDOW_CLASS);
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: PCWSTR(cls_w.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let (lw, lh) = panel_size(&st);
    let init_x = st.settings.pos_x.unwrap_or(100);
    let init_y = st.settings.pos_y.unwrap_or(28);
    let ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let title_w = wide("Smooth Life");
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_CLIPSIBLINGS,
            init_x,
            init_y,
            lw.round() as i32,
            lh.round() as i32,
            None,
            None,
            Some(hinst),
            None,
        )?
    };

    let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as f32 };
    let scale = dpi / 96.0;
    let px_w = (lw * scale).round() as i32;
    let px_h = (lh * scale).round() as i32;
    let (x, y) = match (st.settings.pos_x, st.settings.pos_y) {
        (Some(sx), Some(sy)) => winutil::clamp_to_monitor(sx, sy, px_w, px_h),
        _ => winutil::default_dock_pos(px_w, px_h),
    };

    apply_dwm_glass(hwnd, st.palette.dark);
    unsafe {
        let z = if st.settings.layer == LayerMode::AlwaysOnTop {
            HWND_TOPMOST
        } else {
            HWND_BOTTOM
        };
        let _ = SetWindowPos(hwnd, Some(z), x, y, px_w, px_h, SWP_NOACTIVATE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    let async_box = Arc::new(Mutex::new(SharedAsync::default()));
    let auto_check = st.settings.auto_check_updates;
    let watch_dir = life_path.parent().map(PathBuf::from);
    let smooth_dir = winutil::smooth_config_path().and_then(|p| p.parent().map(PathBuf::from));

    let mut rt = Runtime {
        hwnd,
        d2d,
        rt: None,
        text,
        st,
        life_path,
        settings_path,
        dpi,
        dragging: None,
        pressed_hit: None,
        tracking_leave: false,
        async_box: async_box.clone(),
        life_known,
        visible: true,
        allow_activate: false,
    };
    rt.st.last_width = lw;
    rt.st.last_height = lh;
    rt.add_tray_icon();
    rt.note_layer();

    HOOK_HWND.with(|h| *h.borrow_mut() = hwnd);
    let hook: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_hook),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };

    APP.with(|cell| *cell.borrow_mut() = Some(rt));

    // Minute heartbeat for reminders & daily rollovers.
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_MINUTE, 60_000, None);
    }

    // Spawn live file watchers on life.json folder and Smooth config folder.
    if let Some(dir) = watch_dir {
        spawn_dir_watcher(hwnd, dir);
    }
    if let Some(sdir) = smooth_dir {
        if winutil::life_json_path().parent() != Some(sdir.as_path()) {
            spawn_dir_watcher(hwnd, sdir);
        }
    }

    if auto_check {
        spawn_update_check(hwnd, async_box.clone());
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !hook.0.is_null() {
            let _ = UnhookWinEvent(hook);
        }
    }
    Ok(())
}

fn resolve_palette(settings: &WidgetSettings, compat: &SmoothCompat) -> Palette {
    let sys_dark = winutil::system_is_dark();
    match settings.theme {
        ThemePref::Dark => Palette::dark_default(),
        ThemePref::Light => Palette::light_default(),
        ThemePref::System => {
            if sys_dark {
                Palette::dark_default()
            } else {
                Palette::light_default()
            }
        }
        ThemePref::SyncSmooth => {
            if compat.allow_smooth_theme_sync() {
                if let Some(cfg_path) = winutil::smooth_config_path() {
                    if let Some(pal) = Palette::load_from_smooth_file(&cfg_path, sys_dark) {
                        return pal;
                    }
                }
            }
            if sys_dark {
                Palette::dark_default()
            } else {
                Palette::light_default()
            }
        }
    }
}

fn apply_dwm_glass(hwnd: HWND, dark: bool) {
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let dark_val: u32 = u32::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let corner = DWMWCP_ROUND.0 as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let backdrop = DWMSBT_TRANSIENTWINDOW;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = COLORREF(0);
    }
}

unsafe extern "system" fn foreground_hook(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_obj: i32,
    _id_child: i32,
    _tid: u32,
    _time: u32,
) {
    HOOK_HWND.with(|h| {
        let target = *h.borrow();
        if !target.0.is_null() && hwnd != target {
            let _ = PostMessageW(
                Some(target),
                WM_APP_FOREGROUND,
                WPARAM(hwnd.0 as usize),
                LPARAM(0),
            );
        }
    });
}

fn spawn_dir_watcher(hwnd: HWND, dir: PathBuf) {
    let raw_hwnd = hwnd.0 as usize;
    std::thread::spawn(move || unsafe {
        let wdir = wide(&dir.to_string_lossy());
        let Ok(handle) = CreateFileW(
            PCWSTR(wdir.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) else {
            return;
        };
        let mut buf = vec![0u8; 8192];
        loop {
            let mut bytes = 0u32;
            let ok = ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                false,
                FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
                Some(&mut bytes),
                None,
                None,
            );
            if ok.is_err() {
                break;
            }
            if bytes > 0 {
                let mut offset = 0usize;
                let mut relevant = false;
                while offset < bytes as usize {
                    let info = &*(buf.as_ptr().add(offset) as *const FILE_NOTIFY_INFORMATION);
                    let len = (info.FileNameLength / 2) as usize;
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(
                        info.FileName.as_ptr(),
                        len,
                    ))
                    .to_ascii_lowercase();
                    if (info.Action == FILE_ACTION_MODIFIED
                        || info.Action == FILE_ACTION_RENAMED_NEW_NAME)
                        && (name == "life.json" || name == "config.toml")
                    {
                        relevant = true;
                        break;
                    }
                    if info.NextEntryOffset == 0 {
                        break;
                    }
                    offset += info.NextEntryOffset as usize;
                }
                if relevant {
                    let target = HWND(raw_hwnd as *mut _);
                    let _ = PostMessageW(Some(target), WM_APP_RELOAD, WPARAM(0), LPARAM(0));
                }
            }
        }
    });
}

fn spawn_update_check(hwnd: HWND, shared: Arc<Mutex<SharedAsync>>) {
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let res = updater::check_latest_release();
        if let Ok(mut guard) = shared.lock() {
            guard.latest_release = Some(res);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn spawn_compat_check(hwnd: HWND, shared: Arc<Mutex<SharedAsync>>) {
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let compat = SmoothCompat::evaluate(winutil::detect_smooth_version());
        if let Ok(mut guard) = shared.lock() {
            guard.smooth_compat = Some(compat);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_COMPAT,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

impl Runtime {
    fn scale(&self) -> f32 {
        self.dpi / 96.0
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn ensure_rt(&mut self) -> Result<&ID2D1HwndRenderTarget> {
        if self.rt.is_none() {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut rc);
            }
            let size = D2D_SIZE_U {
                width: (rc.right - rc.left).max(1) as u32,
                height: (rc.bottom - rc.top).max(1) as u32,
            };
            let rprops = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                ..Default::default()
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: size,
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = unsafe { self.d2d.CreateHwndRenderTarget(&rprops, &hprops)? };
            self.rt = Some(rt);
        }
        Ok(self.rt.as_ref().unwrap())
    }

    fn sync_window_size(&mut self) {
        let (lw, lh) = panel_size(&self.st);
        if (lw - self.st.last_width).abs() < 0.5 && (lh - self.st.last_height).abs() < 0.5 {
            return;
        }
        self.st.last_width = lw;
        self.st.last_height = lh;
        let scale = self.scale();
        let px_w = (lw * scale).round() as i32;
        let px_h = (lh * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                px_w,
                px_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Some(rt) = &self.rt {
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: px_w.max(1) as u32,
                    height: px_h.max(1) as u32,
                });
            }
        }
    }

    fn note_layer(&self) {
        AT_BOTTOM.set(self.st.settings.layer == LayerMode::Desktop && self.dragging.is_none());
    }

    /// Takes over the scale of the screen the panel is on now.
    fn follow_dpi(&mut self) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 };
        if dpi != self.dpi {
            self.dpi = dpi;
            self.rt = None;
            self.st.last_width = 0.0;
            self.invalidate();
        }
    }

    fn sync_zorder(&self, front: HWND) {
        self.note_layer();
        if !self.visible {
            return;
        }
        unsafe {
            match self.st.settings.layer {
                LayerMode::AlwaysOnTop => {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                LayerMode::Desktop => {
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_NOTOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    let z = if winutil::is_desktop_window(front) {
                        HWND_TOP
                    } else {
                        HWND_BOTTOM
                    };
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(z),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    fn paint(&mut self) {
        self.st.now = winutil::local_now();
        self.st.leave_missing_tab();
        self.sync_window_size();
        let bounds = RectF::new(0.0, 0.0, self.st.last_width, self.st.last_height);
        if self.ensure_rt().is_err() {
            return;
        }
        let rt = self.rt.as_ref().unwrap().clone();
        unsafe {
            rt.SetDpi(self.dpi, self.dpi);
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            let (hits, content_h, viewport_h) =
                paint_panel(&rt, &self.text, &self.st, bounds, false);
            let res = rt.EndDraw(None, None);
            self.st.hits = hits;
            self.st.content_h = content_h;
            self.st.viewport_h = viewport_h;
            self.st.clamp_scroll();
            if res.is_err() {
                // Device lost: recreate render target on next paint.
                self.rt = None;
            }
            let _ = ValidateRect(Some(self.hwnd), None);
        }
    }

    /// Applies a change to the newest data in the file, saves it and shows the result. Changes made by agents
    /// or other apps in the meantime are kept. Returns `None` when nothing was changed or saved.
    fn edit<R>(&mut self, change: impl Fn(&mut LifeData) -> Option<R>) -> Option<R> {
        let today = self.st.today();
        let known = self.life_known.then_some(&self.st.life);
        let out = match store::change(&self.life_path, today, known, change) {
            Ok((life, out)) => {
                self.st.life = life;
                self.st.data_problem = None;
                self.life_known = true;
                out
            }
            Err(e) => {
                self.st.data_problem = Some(match e {
                    store::StoreError::Damaged { .. } => DataProblem::Unreadable,
                    _ => DataProblem::NotSaved,
                });
                None
            }
        };
        self.invalidate();
        out
    }

    fn save_settings(&mut self) {
        let _ = self.st.settings.save(&self.settings_path);
    }

    fn refresh_palette(&mut self) {
        let next = resolve_palette(&self.st.settings, &self.st.compat);
        let dark_changed = next.dark != self.st.palette.dark;
        self.st.palette = next;
        if dark_changed {
            apply_dwm_glass(self.hwnd, self.st.palette.dark);
        }
        self.invalidate();
    }

    fn show_external(&mut self, parsed: LifeData) {
        if !self.st.show_closed {
            let now_at = Instant::now();
            for p in &parsed.projects {
                let was_open = |old: &smooth_life_core::life::Project| {
                    old.id == p.id && old.status != ProjectStatus::Done
                };
                if p.status == ProjectStatus::Done && self.st.life.projects.iter().any(was_open) {
                    self.st.closing_projects.insert(p.id.clone(), now_at);
                }
            }
        }
        self.st.closing_projects.retain(|id, _| {
            parsed
                .projects
                .iter()
                .any(|p| p.id == *id && p.status == ProjectStatus::Done)
        });
        self.st.life = parsed;
        self.schedule_drop_timer();
    }

    fn reload_external(&mut self) {
        match store::read(&self.life_path) {
            Ok(Some(parsed)) => {
                // A change that was not saved stays on the banner until one is.
                if self.st.data_problem == Some(DataProblem::Unreadable) {
                    self.st.data_problem = None;
                }
                self.life_known = true;
                if parsed != self.st.life {
                    self.show_external(parsed);
                }
            }
            // Keep what is on screen: it is written back with the next change.
            Ok(None) => {}
            Err(_) => self.st.data_problem = Some(DataProblem::Unreadable),
        }
        self.refresh_palette();
        self.invalidate();
    }

    fn schedule_drop_timer(&self) {
        unsafe {
            if self.st.closing_projects.is_empty() || self.st.show_closed {
                let _ = KillTimer(Some(self.hwnd), TIMER_DROP);
                return;
            }
            let mut next_ms = u32::MAX;
            for started in self.st.closing_projects.values() {
                let elapsed = started.elapsed();
                let wait = if elapsed >= PROJECT_DROP {
                    16
                } else if elapsed >= PROJECT_HOLD {
                    25
                } else {
                    (PROJECT_HOLD - elapsed).as_millis().max(16) as u32
                };
                next_ms = next_ms.min(wait);
            }
            if next_ms != u32::MAX {
                let _ = SetTimer(Some(self.hwnd), TIMER_DROP, next_ms, None);
            }
        }
    }

    fn step_drop_timer(&mut self) {
        let live = &self.st.life.projects;
        self.st.closing_projects.retain(|id, started| {
            started.elapsed() < PROJECT_DROP
                && live
                    .iter()
                    .any(|p| p.id == *id && p.status == ProjectStatus::Done)
        });
        self.schedule_drop_timer();
        self.invalidate();
    }

    fn handle_action(&mut self, action: Action) {
        self.st.now = winutil::local_now();
        let today = self.st.today();
        let day = today.add(self.st.day_offset);
        let now = self.st.now;
        match action {
            Action::SwitchTab(tab) => {
                if self.st.tab != Tab::Settings && tab == Tab::Settings {
                    self.st.prev_tab = self.st.tab;
                }
                self.st.tab = tab;
                self.st.scroll_y = 0.0;
                self.st.input_focused = false;
                self.invalidate();
            }
            Action::SelectDay(offset) => {
                self.st.day_offset = offset.clamp(-6, 0);
                self.invalidate();
            }
            Action::StepHabit { id, delta } => {
                self.edit(|l| l.step_habit(day, &id, delta, now));
            }
            Action::ToggleHabit(id) => {
                self.edit(|l| l.toggle_habit(day, &id, now));
            }
            Action::ToggleTask(id) => {
                self.edit(|l| l.toggle_task(&id, now));
            }
            Action::DeleteTask(id) => {
                self.edit(|l| l.delete_task(&id).then_some(()));
            }
            Action::ClearDoneTasks => {
                self.edit(|l| (l.clear_done_tasks() > 0).then_some(()));
            }
            Action::ToggleProject(id) => {
                if let Some(status) = self.edit(|l| l.toggle_project(&id, now)) {
                    if status == ProjectStatus::Done && !self.st.show_closed {
                        self.st.closing_projects.insert(id, Instant::now());
                        self.schedule_drop_timer();
                    } else {
                        self.st.closing_projects.remove(&id);
                    }
                }
            }
            Action::DeleteProject(id) => {
                if self.edit(|l| l.delete_project(&id).then_some(())).is_some() {
                    self.st.closing_projects.remove(&id);
                }
            }
            Action::ToggleShowClosed => {
                self.st.show_closed ^= true;
                if self.st.show_closed {
                    self.st.closing_projects.clear();
                }
                self.invalidate();
            }
            Action::ToggleFollowUp(id) => {
                self.edit(|l| l.toggle_followup(&id, now));
            }
            Action::SnoozeFollowUp(id) => {
                self.edit(|l| l.snooze_followup(&id, 1, today));
            }
            Action::DeleteFollowUp(id) => {
                self.edit(|l| l.delete_followup(&id).then_some(()));
            }
            Action::ClearDoneFollowUps => {
                self.edit(|l| (l.clear_done_followups() > 0).then_some(()));
            }
            Action::ShowDrafts(drafts) => {
                self.st.show_drafts = drafts;
                self.st.scroll_y = 0.0;
                self.invalidate();
            }
            Action::ToggleStoryCheck => {
                self.st.settings.story_check ^= true;
                self.save_settings();
                self.invalidate();
            }
            Action::OpenLink(uri) => winutil::open_target(&uri),
            Action::OpenT3Thread(tid) => {
                if let Some(uri) = winutil::t3_thread_uri(&tid) {
                    winutil::open_target(&uri);
                } else {
                    winutil::open_target("t3code://");
                }
            }
            Action::FocusInput => {
                self.st.input_focused = true;
                self.allow_activate = true;
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.allow_activate = false;
                self.invalidate();
            }
            Action::SubmitInput => {
                let text = self.st.active_draft().trim().to_string();
                if text.is_empty() {
                    return;
                }
                let on_followups = self.st.tab == Tab::FollowUps;
                let added = self.edit(|l| {
                    if on_followups {
                        l.add_followup(&text, today, now, "").map(Added::FollowUp)
                    } else {
                        l.quick_add(&text, today, now, "")
                    }
                });
                // The text stays in the box unless it was saved.
                if let Some(added) = added {
                    self.st.active_draft_mut().clear();
                    if matches!(added, Added::FollowUp(_)) {
                        self.st.tab = Tab::FollowUps;
                    }
                }
            }
            Action::ToggleReminders => {
                self.st.settings.reminders ^= true;
                self.save_settings();
                self.invalidate();
            }
            Action::CycleWaterInterval => {
                self.st.settings.water_interval_minutes =
                    match self.st.settings.water_interval_minutes {
                        0 => 60,
                        60 => 90,
                        90 => 120,
                        _ => 0,
                    };
                self.save_settings();
                self.invalidate();
            }
            Action::SetLayer(layer) => {
                self.st.settings.layer = layer;
                self.save_settings();
                let front = unsafe { GetForegroundWindow() };
                self.sync_zorder(front);
                self.invalidate();
            }
            Action::SetTheme(theme) => {
                self.st.settings.theme = theme;
                self.save_settings();
                self.refresh_palette();
            }
            Action::SetCompatPolicy(policy) => {
                self.st.settings.compat_policy = policy;
                self.save_settings();
                self.invalidate();
            }
            Action::ToggleAutostart => {
                if let Ok(exe) = std::env::current_exe() {
                    let target = !self.st.autostart;
                    if winutil::set_autostart(target, &exe) {
                        self.st.autostart = target;
                    }
                }
                self.invalidate();
            }
            Action::ResetPosition => {
                self.st.settings.pos_x = None;
                self.st.settings.pos_y = None;
                self.save_settings();
                let scale = self.scale();
                let px_w = (self.st.last_width * scale).round() as i32;
                let px_h = (self.st.last_height * scale).round() as i32;
                let (x, y) = winutil::default_dock_pos(px_w, px_h);
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.follow_dpi();
            }
            Action::OpenLifeJson => winutil::open_target(&self.life_path.to_string_lossy()),
            Action::OpenDataFolder => {
                if let Some(dir) = self.life_path.parent() {
                    winutil::open_target(&dir.to_string_lossy());
                }
            }
            Action::CheckUpdates => {
                self.st.update_status = Some("Checking GitHub releases...".into());
                self.invalidate();
                spawn_update_check(self.hwnd, self.async_box.clone());
                spawn_compat_check(self.hwnd, self.async_box.clone());
            }
            Action::ApplyUpdate => {
                if let Some(rel) = self.st.update_available.clone() {
                    self.st.update_status = Some(format!("Downloading v{}...", rel.version));
                    self.invalidate();
                    match updater::apply_update(&rel) {
                        Ok(()) => unsafe {
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        },
                        Err(e) => {
                            self.st.update_status = Some(format!("Update failed: {e}"));
                            self.invalidate();
                        }
                    }
                }
            }
            Action::DismissCompatBanner => {
                if let Some(v) = self.st.compat.untested_version() {
                    self.st.settings.dismissed_smooth_notice = Some(v.to_string());
                    self.save_settings();
                    self.invalidate();
                }
            }
            Action::ResumeStandalone => {
                self.st.settings.compat_policy = smooth_life_core::compat::CompatPolicy::Fallback;
                self.save_settings();
                self.invalidate();
            }
            Action::HideToTray => {
                self.visible = false;
                self.st.input_focused = false;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
        }
    }

    fn show_from_tray(&mut self) {
        self.visible = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let front = GetForegroundWindow();
            self.sync_zorder(front);
        }
        self.invalidate();
    }

    fn add_tray_icon(&self) {
        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_APP_TRAY,
                hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                ..Default::default()
            };
            copy_wide_buf(&mut nid.szTip, "Smooth Life — Daily Status Companion");
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    fn remove_tray_icon(&self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn show_balloon(&self, title: &str, body: &str) {
        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_INFO,
                dwInfoFlags: NIIF_INFO,
                ..Default::default()
            };
            copy_wide_buf(&mut nid.szInfoTitle, title);
            copy_wide_buf(&mut nid.szInfo, body);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn check_reminders(&mut self) {
        self.st.now = winutil::local_now();
        let cfg = self.st.settings.reminder_cfg();
        if let Some(rem) = self
            .st
            .life
            .next_reminder(&cfg, self.st.now, &mut self.st.nudges)
        {
            match rem {
                LifeReminder::Water { count, target } => self.show_balloon(
                    "Time for water",
                    &format!("{count} of {target} glasses logged today."),
                ),
                LifeReminder::Meds { missing, .. } => self.show_balloon(
                    "Daily check-in",
                    &format!("Still open: {}", missing.join(", ")),
                ),
                LifeReminder::Move { .. } => self.show_balloon(
                    "Step outside",
                    "No walk, outside time, or workout logged yet.",
                ),
                LifeReminder::FollowUps {
                    count,
                    who,
                    subject,
                } => {
                    let body = if count > 1 {
                        format!("{count} follow-ups due (including {who}).")
                    } else if subject.is_empty() {
                        who
                    } else {
                        format!("{who} — {subject}")
                    };
                    self.show_balloon("Follow-up due", &body);
                }
            }
        }
    }
}

/// Shows the menu of the panel and the tray icon. The menu handles messages of its own while it is open, so the
/// state must not be held here.
fn show_tray_menu(hwnd: HWND) {
    let Some((visible, layer, policy)) = with_app(|rt| {
        let set = &rt.st.settings;
        (rt.visible, set.layer, set.compat_policy)
    }) else {
        return;
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, text: &str, checked: bool| {
            let w = wide(text);
            let flags = MF_STRING
                | if checked {
                    MF_CHECKED
                } else {
                    Default::default()
                };
            let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
        };
        add(
            IDM_SHOW,
            if visible {
                "Bring panel to view"
            } else {
                "Show Life Status"
            },
            false,
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(
            IDM_LAYER_DESKTOP,
            "Rest on desktop (behind windows)",
            layer == LayerMode::Desktop,
        );
        add(
            IDM_LAYER_TOP,
            "Keep on top",
            layer == LayerMode::AlwaysOnTop,
        );
        add(
            IDM_STRICT_PAUSE,
            "Pause automatically if Smooth upgrades ahead",
            policy == smooth_life_core::compat::CompatPolicy::StrictPause,
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(IDM_RESET_POS, "Reset desktop position", false);
        add(IDM_CHECK_UPDATE, "Check for updates", false);
        add(IDM_OPEN_LIFE, "Open life.json", false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(IDM_QUIT, "Quit Smooth Life", false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
    }
}

fn copy_wide_buf(dst: &mut [u16], src: &str) {
    dst.fill(0);
    let cap = dst.len().saturating_sub(1);
    for (d, c) in dst.iter_mut().take(cap).zip(src.encode_utf16()) {
        *d = c;
    }
}

fn hit_test(st: &WidgetState, x: f32, y: f32) -> Option<usize> {
    st.hits.iter().rposition(|h| h.rect.contains(x, y))
}

fn cursor_dips(hwnd: HWND, lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(1.0);
    let _ = hwnd;
    (x / scale, y / scale)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => {
            // Avoid stealing keyboard focus from active apps on normal clicks (habit toggles, +1 water, etc.).
            let allow = with_app(|rt| rt.allow_activate).unwrap_or(false);
            return LRESULT(if allow { 1 } else { 3 }); // MA_ACTIVATE=1, MA_NOACTIVATE=3
        }
        WM_WINDOWPOSCHANGING => {
            // Sent while the widget moves or resizes itself, so its state is often in use right now.
            if AT_BOTTOM.get() {
                let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                let front = GetForegroundWindow();
                if !winutil::is_desktop_window(front) && wp.hwndInsertAfter != HWND_BOTTOM {
                    wp.hwndInsertAfter = HWND_BOTTOM;
                }
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            with_app(|rt| {
                rt.paint();
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            with_app(|rt| {
                if let Some((sx, sy, wx, wy)) = rt.dragging {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let scale = rt.scale();
                    let px_w = (rt.st.last_width * scale).round() as i32;
                    let px_h = (rt.st.last_height * scale).round() as i32;
                    let (nx, ny) =
                        winutil::clamp_to_monitor(wx + (pt.x - sx), wy + (pt.y - sy), px_w, px_h);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    rt.follow_dpi();
                    return;
                }
                if !rt.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    rt.tracking_leave = true;
                }
                let (dx, dy) = cursor_dips(hwnd, lparam, rt.dpi);
                let next = hit_test(&rt.st, dx, dy);
                if next != rt.st.hover_idx {
                    rt.st.hover_idx = next;
                    rt.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|rt| {
                rt.tracking_leave = false;
                if rt.st.hover_idx.is_some() {
                    rt.st.hover_idx = None;
                    rt.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            with_app(|rt| {
                let (dx, dy) = cursor_dips(hwnd, lparam, rt.dpi);
                let hit = hit_test(&rt.st, dx, dy);
                if let Some(idx) = hit {
                    rt.pressed_hit = Some(idx);
                    if !matches!(
                        rt.st.hits.get(idx).map(|h| &h.action),
                        Some(Action::FocusInput)
                    ) && rt.st.input_focused
                    {
                        rt.st.input_focused = false;
                        rt.invalidate();
                    }
                    let _ = SetCapture(hwnd);
                } else {
                    if rt.st.input_focused {
                        rt.st.input_focused = false;
                        rt.invalidate();
                    }
                    let mut pt = POINT::default();
                    let mut rc = RECT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = GetWindowRect(hwnd, &mut rc);
                    rt.dragging = Some((pt.x, pt.y, rc.left, rc.top));
                    let _ = SetCapture(hwnd);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|rt| {
                let _ = ReleaseCapture();
                if rt.dragging.take().is_some() {
                    let mut rc = RECT::default();
                    if GetWindowRect(hwnd, &mut rc).is_ok() {
                        rt.st.settings.pos_x = Some(rc.left);
                        rt.st.settings.pos_y = Some(rc.top);
                        rt.save_settings();
                    }
                    let front = GetForegroundWindow();
                    rt.sync_zorder(front);
                    return;
                }
                if let Some(pressed) = rt.pressed_hit.take() {
                    let (dx, dy) = cursor_dips(hwnd, lparam, rt.dpi);
                    if hit_test(&rt.st, dx, dy) == Some(pressed) {
                        if let Some(act) = rt.st.hits.get(pressed).map(|h| h.action.clone()) {
                            rt.handle_action(act);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            show_tray_menu(hwnd);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            with_app(|rt| {
                let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                rt.st.scroll_y -= delta * 36.0;
                rt.st.clamp_scroll();
                // Re-evaluate hover under current cursor.
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool() {
                    let scale = rt.scale();
                    rt.st.hover_idx = hit_test(&rt.st, pt.x as f32 / scale, pt.y as f32 / scale);
                }
                rt.invalidate();
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            with_app(|rt| {
                if !rt.st.input_focused {
                    return;
                }
                let vk = wparam.0 as u16;
                if vk == VK_RETURN.0 {
                    rt.handle_action(Action::SubmitInput);
                } else if vk == VK_ESCAPE.0 {
                    if !rt.st.active_draft().is_empty() {
                        rt.st.active_draft_mut().clear();
                    } else {
                        rt.st.input_focused = false;
                    }
                    rt.invalidate();
                } else if vk == VK_BACK.0 {
                    rt.st.active_draft_mut().pop();
                    rt.invalidate();
                } else if vk == VK_V.0 && (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 {
                    if let Some(clip) = winutil::copy_clipboard_text() {
                        let clean: String = clip.chars().filter(|ch| !ch.is_control()).collect();
                        rt.st.active_draft_mut().push_str(&clean);
                        rt.invalidate();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            with_app(|rt| {
                if !rt.st.input_focused {
                    return;
                }
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if !ch.is_control() {
                        rt.st.active_draft_mut().push(ch);
                        rt.invalidate();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KILLFOCUS => {
            with_app(|rt| {
                if rt.st.input_focused {
                    rt.st.input_focused = false;
                    rt.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with_app(|rt| {
                rt.dpi = ((wparam.0 & 0xFFFF) as u32).max(96) as f32;
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                rt.rt = None;
                rt.invalidate();
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            with_app(|rt| match wparam.0 {
                TIMER_MINUTE => {
                    if rt.st.data_problem.is_some() {
                        rt.reload_external();
                    }
                    rt.check_reminders();
                    rt.invalidate();
                }
                TIMER_DROP => rt.step_drop_timer(),
                TIMER_RELOAD_DEBOUNCE => {
                    let _ = KillTimer(Some(hwnd), TIMER_RELOAD_DEBOUNCE);
                    rt.reload_external();
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_RELOAD => {
            let _ = SetTimer(Some(hwnd), TIMER_RELOAD_DEBOUNCE, 220, None);
            return LRESULT(0);
        }
        WM_APP_FOREGROUND => {
            let front = HWND(wparam.0 as *mut _);
            with_app(|rt| {
                rt.sync_zorder(front);
            });
            return LRESULT(0);
        }
        WM_APP_UPDATE => {
            with_app(|rt| {
                let taken = rt
                    .async_box
                    .lock()
                    .ok()
                    .and_then(|mut g| g.latest_release.take());
                if let Some(res) = taken {
                    match res {
                        Ok(Some(rel)) => {
                            rt.st.update_status = Some(format!("Update v{} ready", rel.version));
                            rt.st.update_available = Some(rel);
                        }
                        Ok(None) => {
                            rt.st.update_status =
                                Some(format!("Up to date (v{})", env!("CARGO_PKG_VERSION")));
                        }
                        Err(_) => {
                            rt.st.update_status = Some("Could not check GitHub releases".into());
                        }
                    }
                    rt.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_APP_COMPAT => {
            with_app(|rt| {
                let taken = rt
                    .async_box
                    .lock()
                    .ok()
                    .and_then(|mut g| g.smooth_compat.take());
                if let Some(compat) = taken {
                    rt.st.compat = compat;
                    rt.refresh_palette();
                }
            });
            return LRESULT(0);
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                with_app(|rt| {
                    rt.show_from_tray();
                });
            } else if ev == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            }
            return LRESULT(0);
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            with_app(|rt| match id {
                IDM_SHOW => rt.show_from_tray(),
                IDM_LAYER_DESKTOP => rt.handle_action(Action::SetLayer(LayerMode::Desktop)),
                IDM_LAYER_TOP => rt.handle_action(Action::SetLayer(LayerMode::AlwaysOnTop)),
                IDM_STRICT_PAUSE => {
                    let next = if rt.st.settings.compat_policy
                        == smooth_life_core::compat::CompatPolicy::StrictPause
                    {
                        smooth_life_core::compat::CompatPolicy::Fallback
                    } else {
                        smooth_life_core::compat::CompatPolicy::StrictPause
                    };
                    rt.handle_action(Action::SetCompatPolicy(next));
                }
                IDM_RESET_POS => rt.handle_action(Action::ResetPosition),
                IDM_CHECK_UPDATE => {
                    rt.show_from_tray();
                    rt.handle_action(Action::CheckUpdates);
                }
                IDM_OPEN_LIFE => rt.handle_action(Action::OpenLifeJson),
                IDM_QUIT => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_DESTROY => {
            with_app(|rt| rt.remove_tray_icon());
            // Let go of the state before the program ends, and not while it is still borrowed.
            drop(APP.with(|c| c.try_borrow_mut().ok().and_then(|mut app| app.take())));
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
