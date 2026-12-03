//! The desktop window (probe P4): a bottom-most `Progman` window over the whole virtual
//! screen that paints the user's wallpaper, then registered with `SetShellWindow` so
//! `GetShellWindow()` (used by apps, and by the overlay for unelevated launches) finds it.
//!
//! The wallpaper is drawn once into an off-screen bitmap with GDI+ (which reads JPEG and
//! PNG; plain GDI reads only BMP) and the file is let go at once, so Windows can rewrite it.

use crate::log::log;
use crate::shell_wallpaper::{self, Pictures};
use crate::wallpaper::{placements, style, Style};
use crate::work_area::Rect;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[repr(C)]
struct StartupInput {
    version: u32,
    debug_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "gdiplus")]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdipCreateBitmapFromFile(file: *const u16, image: *mut *mut c_void) -> i32;
    fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipCreateFromHDC(dc: HDC, graphics: *mut *mut c_void) -> i32;
    fn GdipSetClipRectI(graphics: *mut c_void, x: i32, y: i32, width: i32, height: i32, mode: i32) -> i32;
    fn GdipDrawImageRectI(graphics: *mut c_void, image: *mut c_void, x: i32, y: i32, width: i32, height: i32) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipCreateTexture(image: *mut c_void, wrap_mode: i32, brush: *mut *mut c_void) -> i32;
    fn GdipFillRectangleI(graphics: *mut c_void, brush: *mut c_void, x: i32, y: i32, width: i32, height: i32) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
}

thread_local! {
    /// The painted wallpaper, the size of the virtual screen.
    static PICTURE: Cell<HBITMAP> = const { Cell::new(null_mut()) };
}
static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The registered message the overlay posts when `wallpapers.json` changes (0 until registered).
static CHANGED: AtomicU32 = AtomicU32::new(0);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn virtual_screen() -> Rect {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        Rect { left, top, right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    }
}

/// Creates the desktop window on the calling thread (which must pump messages) and makes
/// it the shell window.
pub fn create() {
    unsafe {
        let mut token = 0;
        let input = StartupInput { version: 1, debug_callback: null_mut(), suppress_background_thread: 0, suppress_external_codecs: 0 };
        if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
            log("desktop: GDI+ did not start; the wallpaper stays black");
        }
        let class = wide("Progman");
        let instance = GetModuleHandleW(null());
        let window_class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..std::mem::zeroed() };
        // Registered already by an earlier create (a visit from Explorer gives the shell back).
        if RegisterClassW(&window_class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            log("desktop: could not register Progman");
            return;
        }
        let screen = virtual_screen();
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("Program Manager").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            screen.left,
            screen.top,
            screen.right - screen.left,
            screen.bottom - screen.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            log("desktop: could not create Progman");
            return;
        }
        WINDOW.store(window as usize, Ordering::Relaxed);
        let changed = RegisterWindowMessageW(wide(shell_wallpaper::CHANGED).as_ptr());
        ChangeWindowMessageFilterEx(window, changed, MSGFLT_ALLOW, null_mut());
        CHANGED.store(changed, Ordering::Relaxed);
        repaint(window);
        SetWindowPos(window, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        // SetShellWindow is exported by user32 but not in its import library.
        let shell_window = GetProcAddress(GetModuleHandleW(wide("user32.dll").as_ptr()), c"SetShellWindow".as_ptr().cast());
        let registered = shell_window.is_some_and(|function| {
            let set: unsafe extern "system" fn(HWND) -> i32 = std::mem::transmute(function);
            set(window) != 0
        });
        log(&format!("desktop: Progman {window:?} created; SetShellWindow {}; GetShellWindow() = {:?}", if registered { "ok" } else { "failed" }, GetShellWindow()));
    }
}

/// Redraws the wallpaper into the off-screen bitmap and asks the window to show it.
fn repaint(window: HWND) {
    unsafe {
        let screen = virtual_screen();
        let (width, height) = (screen.right - screen.left, screen.bottom - screen.top);
        let screen_dc = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen_dc);
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        ReleaseDC(null_mut(), screen_dc);
        let previous = SelectObject(dc, bitmap);
        let fill = RECT { left: 0, top: 0, right: width, bottom: height };
        FillRect(dc, &fill, GetSysColorBrush(COLOR_BACKGROUND));
        draw_wallpaper(dc, screen);
        SelectObject(dc, previous);
        DeleteDC(dc);
        let old = PICTURE.replace(bitmap);
        if !old.is_null() {
            DeleteObject(old);
        }
        SetWindowPos(window, null_mut(), screen.left, screen.top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        InvalidateRect(window, null(), 0);
    }
}

/// A `REG_SZ` value of `HKCU\Control Panel\Desktop`; empty when it is missing.
fn desktop_setting(name: &str) -> String {
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide("Control Panel\\Desktop").as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), buffer.as_mut_ptr().cast(), &mut size) };
    if status != 0 {
        return String::new();
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// The monitor pictures the overlay chose (`wallpapers.json`); none when there is no file.
fn chosen_pictures() -> Pictures {
    crate::log::folder().and_then(|folder| std::fs::read_to_string(folder.join(shell_wallpaper::FILE)).ok()).map(|text| shell_wallpaper::parse(&text)).unwrap_or_default()
}

/// Draws each monitor's picture in the registry's style: the one the overlay chose for that
/// monitor, else Windows' wallpaper. Leaves the fill when there is none or it cannot be read.
unsafe fn draw_wallpaper(dc: HDC, screen: Rect) {
    let mut path = [0u16; 260];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, path.as_mut_ptr().cast(), 0) };
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    let windows_picture = String::from_utf16_lossy(&path[..end]);
    let (pictures, style) = (chosen_pictures(), style(&desktop_setting("WallpaperStyle"), &desktop_setting("TileWallpaper")));
    let mut graphics = null_mut();
    if unsafe { GdipCreateFromHDC(dc, &mut graphics) } != 0 {
        return;
    }
    // Monitor rects are in screen coordinates; the bitmap starts at the screen's corner.
    let at = |rect: Rect| Rect { left: rect.left - screen.left, top: rect.top - screen.top, right: rect.right - screen.left, bottom: rect.bottom - screen.top };
    for (device, monitor) in crate::appbar::monitor_devices() {
        // A chosen picture that cannot be read falls back to Windows' wallpaper.
        let candidates = [pictures.get(&device).map(String::as_str).unwrap_or(""), windows_picture.as_str()];
        let Some(image) = candidates.into_iter().filter(|path| !path.is_empty()).find_map(|path| {
            let mut image = null_mut();
            if unsafe { GdipCreateBitmapFromFile(wide(path).as_ptr(), &mut image) } == 0 {
                return Some(image);
            }
            log(&format!("desktop: could not read the wallpaper {path}"));
            None
        }) else {
            continue;
        };
        let (mut width, mut height) = (0, 0);
        unsafe {
            GdipGetImageWidth(image, &mut width);
            GdipGetImageHeight(image, &mut height);
            if width > 0 && height > 0 {
                let area = at(monitor);
                GdipSetClipRectI(graphics, area.left, area.top, area.right - area.left, area.bottom - area.top, 0);
                for place in placements(style, (width as i32, height as i32), monitor, screen) {
                    let place = at(place);
                    if style == Style::Tile {
                        let mut brush = null_mut();
                        if GdipCreateTexture(image, 0, &mut brush) == 0 {
                            GdipFillRectangleI(graphics, brush, place.left, place.top, place.right - place.left, place.bottom - place.top);
                            GdipDeleteBrush(brush);
                        }
                    } else {
                        GdipDrawImageRectI(graphics, image, place.left, place.top, place.right - place.left, place.bottom - place.top);
                    }
                }
            }
            GdipDisposeImage(image);
        }
    }
    unsafe { GdipDeleteGraphics(graphics) };
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => unsafe {
            let mut paint = std::mem::zeroed();
            let dc = BeginPaint(window, &mut paint);
            let source = CreateCompatibleDC(dc);
            let previous = SelectObject(source, PICTURE.get());
            let RECT { left, top, right, bottom } = paint.rcPaint;
            BitBlt(dc, left, top, right - left, bottom - top, source, left, top, SRCCOPY);
            SelectObject(source, previous);
            DeleteDC(source);
            EndPaint(window, &paint);
            0
        },
        WM_ERASEBKGND => 1,
        // Stay under every other window, whatever asks to raise this one.
        WM_WINDOWPOSCHANGING => unsafe {
            let position = &mut *(lparam as *mut WINDOWPOS);
            position.hwndInsertAfter = HWND_BOTTOM;
            position.flags &= !SWP_NOZORDER;
            0
        },
        WM_SETTINGCHANGE if wparam == SPI_SETDESKWALLPAPER as usize => {
            repaint(window);
            0
        }
        WM_DISPLAYCHANGE => {
            repaint(window);
            0
        }
        changed if changed != 0 && changed == CHANGED.load(Ordering::Relaxed) => {
            repaint(window);
            0
        }
        // The desktop is closed only by `close` below (Alt+F4 on it must not remove it).
        WM_CLOSE if wparam != CLOSE_FROM_HOST => 0,
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

const CLOSE_FROM_HOST: usize = 0x4f53;

/// Closes the desktop window from any thread, so Explorer can register its own.
pub fn close() {
    let window = WINDOW.swap(0, Ordering::Relaxed);
    if window != 0 {
        unsafe { PostMessageW(window as HWND, WM_CLOSE, CLOSE_FROM_HOST, 0) };
    }
}
