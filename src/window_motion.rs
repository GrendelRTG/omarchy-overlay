use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};
/// One animation frame: posted by the pacer thread right after Windows composes the screen.
pub(super) const FRAME_MESSAGE: u32 = WM_APP + 80;
pub(super) struct Motion {
    tween: crate::motion::Tween,
    /// Set on the first frame, so every window moved by one layout pass starts together.
    started: Option<std::time::Instant>,
    /// The window's invisible border, read once: reading it every frame costs a call into
    /// the app and DWM, and DWM may still report the previous frame during a move.
    insets: (i32, i32, i32, i32),
    /// The stand-in that plays the move, when Windows allowed one.
    proxy: Option<Proxy>,
}
impl Motion {
    fn elapsed(&self) -> u32 {
        self.started.map_or(0, |s| {
            s.elapsed().as_millis().min(u128::from(u32::MAX)) as u32
        })
    }
}
/// A window of ours that shows a live DWM picture of an app window. The app is moved
/// once, faded out; the picture glides instead, so a slow app cannot make the move stutter.
pub(super) struct Proxy {
    hwnd: HWND,
    thumbnail: isize,
    alpha: Option<u8>,
}
const PROXY_CLASS: &str = "OmarchyOverlay.MotionProxy";
unsafe extern "system" fn proxy_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}
/// Shows the stand-in over `h`, then fades `h` out. None leaves `h` untouched.
unsafe fn open_proxy(
    opacity: &mut opacity::Engine,
    h: HWND,
    from: Rect,
    insets: (i32, i32, i32, i32),
) -> Option<Proxy> {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    let class = wide(PROXY_CLASS);
    REGISTERED.get_or_init(|| {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proxy_proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        });
    });
    let proxy = CreateWindowExW(
        // No surface of its own: resizing it every frame costs nothing, DWM draws the picture.
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
        class.as_ptr(),
        null(),
        WS_POPUP,
        from.x,
        from.y,
        from.w,
        from.h,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    if proxy.is_null() {
        return None;
    }
    // Same corners as the app (Window corners may have made them square or round).
    let mut corners = 0i32;
    if DwmGetWindowAttribute(h, 33, &mut corners as *mut _ as _, size_of::<i32>() as u32) >= 0 {
        DwmSetWindowAttribute(proxy, 33, &corners as *const _ as _, size_of::<i32>() as u32);
    }
    let mut thumbnail = 0;
    if DwmRegisterThumbnail(proxy, h, &mut thumbnail) < 0 {
        DestroyWindow(proxy);
        return None;
    }
    let mut p = Proxy {
        hwnd: proxy,
        thumbnail,
        alpha: None,
    };
    p.show(h, from, insets);
    // Just above the app, so whatever covered it still covers the picture.
    let above = GetWindow(h, GW_HWNDPREV);
    let topmost = |w: HWND| GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
    let after = if above.is_null() || topmost(above) && !topmost(h) {
        HWND_TOP
    } else {
        above
    };
    SetWindowPos(
        proxy,
        after,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    match opacity.hide(h) {
        Ok(alpha) => {
            p.alpha = alpha;
            Some(p)
        }
        Err(_) => {
            p.close();
            None
        }
    }
}
impl Proxy {
    unsafe fn show(&self, h: HWND, at: Rect, (left, top, right, bottom): (i32, i32, i32, i32)) {
        let mut r: RECT = zeroed();
        GetWindowRect(h, &mut r);
        // The app's own size, less its invisible border, fills the stand-in.
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: at.w,
                bottom: at.h,
            },
            rcSource: RECT {
                left,
                top,
                right: r.right - r.left - right,
                bottom: r.bottom - r.top - bottom,
            },
            opacity: 255,
            fVisible: 1,
            fSourceClientAreaOnly: 0,
        };
        DwmUpdateThumbnailProperties(self.thumbnail, &properties);
    }
    unsafe fn step(&self, h: HWND, at: Rect, insets: (i32, i32, i32, i32)) {
        SetWindowPos(
            self.hwnd,
            null_mut(),
            at.x,
            at.y,
            at.w,
            at.h,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        );
        self.show(h, at, insets);
    }
    unsafe fn close(self) {
        DwmUnregisterThumbnail(self.thumbnail);
        DestroyWindow(self.hwnd);
    }
    /// Puts the app back exactly where the picture ends, then removes the picture.
    unsafe fn finish(self, opacity: &mut opacity::Engine, h: HWND) {
        if IsWindow(h) != 0 {
            opacity.reveal(h, self.alpha);
        }
        self.close();
    }
}
unsafe fn allowed() -> bool {
    let mut enabled = 0i32;
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        &mut enabled as *mut _ as _,
        0,
    ) != 0
        && enabled != 0
}
static PACING: AtomicBool = AtomicBool::new(false);
/// Set while a frame message waits in the queue, so a busy main thread gets one, not a pile.
static PENDING: AtomicBool = AtomicBool::new(false);
static PACER: OnceLock<std::thread::Thread> = OnceLock::new();
/// Frames follow the screen: DwmFlush returns once per composed frame (every 16.7 ms at
/// 60 Hz), where a 16 ms SetTimer fires on the 15.6 ms system tick, often every 31 ms.
unsafe fn start_pacing(main: HWND) {
    PACING.store(true, Ordering::SeqCst);
    let main = main as isize;
    PACER
        .get_or_init(|| {
            std::thread::spawn(move || loop {
                if !PACING.load(Ordering::SeqCst) {
                    std::thread::park();
                    continue;
                }
                if DwmFlush() < 0 {
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
                if PACING.load(Ordering::SeqCst) && !PENDING.swap(true, Ordering::SeqCst) {
                    PostMessageW(main as HWND, FRAME_MESSAGE, 0, 0);
                }
            })
            .thread()
            .clone()
        })
        .unpark();
}
fn stop_pacing() {
    PACING.store(false, Ordering::SeqCst);
}
impl App {
    pub(super) unsafe fn arrange_window(&mut self, h: HWND, target: Rect) {
        let target = self.groupbar_room(h, target);
        let target = match self
            .saved
            .get(&(h as isize))
            .filter(|_| self.pseudo.contains(&(h as isize)))
        {
            Some(saved) => {
                let r = saved.normal_screen;
                layout::pseudo(target, r.right - r.left, r.bottom - r.top)
            }
            None => target,
        };
        if !self.config.animations
            || !allowed()
            || self.drag.is_some()
            || GetAsyncKeyState(VK_LBUTTON as i32) < 0
        {
            if let Some(proxy) = self.motions.remove(&(h as isize)).and_then(|m| m.proxy) {
                proxy.finish(&mut self.opacity, h);
            }
            position(h, target);
            return;
        }
        let key = h as isize;
        let running = self.motions.remove(&key);
        let from = match &running {
            Some(m) => m.tween.at(m.elapsed()),
            None => visible_rect(h),
        };
        if from == target && running.is_none() {
            return;
        }
        // A window already moving keeps its border; reading it mid-move may be stale.
        let (insets, proxy) = match running {
            Some(m) => (m.insets, m.proxy),
            None => (frame_insets(h), None),
        };
        let proxy = proxy.or_else(|| open_proxy(&mut self.opacity, h, from, insets));
        if proxy.is_some() {
            // Faded out, the app moves and repaints once, while the picture glides.
            place(h, target, insets);
        }
        self.motions.insert(
            key,
            Motion {
                tween: crate::motion::Tween {
                    from,
                    to: target,
                    milliseconds: self.config.animation_duration_ms,
                },
                started: None,
                insets,
                proxy,
            },
        );
        start_pacing(self.main);
    }
    pub(super) unsafe fn finish_motion(&mut self, finish: bool) {
        for (key, motion) in self.motions.drain() {
            let h = key as HWND;
            match motion.proxy {
                Some(proxy) => proxy.finish(&mut self.opacity, h),
                None if finish && self.saved.get(&key).is_some_and(|s| s.matches(h)) => {
                    position(h, motion.tween.to)
                }
                None => {}
            }
        }
        stop_pacing();
    }
    pub(super) unsafe fn motion_tick(&mut self) {
        PENDING.store(false, Ordering::SeqCst);
        let mut info: GUITHREADINFO = zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        if !self.config.animations
            || !allowed()
            || GetGUIThreadInfo(0, &mut info) != 0 && info.flags & GUI_INMOVESIZE != 0
        {
            self.finish_motion(true);
            return;
        }
        if !self.active {
            self.finish_motion(false);
            return;
        }
        let mut done = Vec::new();
        let now = std::time::Instant::now();
        for (&key, m) in &mut self.motions {
            let h = key as HWND;
            if !self.saved.get(&key).is_some_and(|s| s.matches(h)) || IsIconic(h) != 0 {
                done.push(key);
                continue;
            }
            // What is placed now shows on the next refresh, so the first frame already moves.
            m.started
                .get_or_insert(now - std::time::Duration::from_millis(16));
            let elapsed = m.elapsed();
            let at = m.tween.at(elapsed);
            match &m.proxy {
                Some(proxy) => proxy.step(h, at, m.insets),
                None => place(h, at, m.insets),
            }
            if elapsed >= m.tween.milliseconds {
                done.push(key);
            }
        }
        for key in done {
            if let Some(proxy) = self.motions.remove(&key).and_then(|m| m.proxy) {
                proxy.finish(&mut self.opacity, key as HWND);
            }
        }
        if self.motions.is_empty() {
            stop_pacing();
        }
    }
}
unsafe fn visible_rect(h: HWND) -> Rect {
    let mut r: RECT = zeroed();
    if DwmGetWindowAttribute(
        h,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut r as *mut _ as _,
        size_of::<RECT>() as u32,
    ) < 0
    {
        GetWindowRect(h, &mut r);
    }
    Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    }
}
