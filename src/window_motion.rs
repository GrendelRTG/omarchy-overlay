use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};
/// One animation frame: posted by the pacer thread right after Windows composes the screen.
pub(super) const FRAME_MESSAGE: u32 = WM_APP + 80;
pub(super) struct Motion {
    tween: crate::motion::Tween,
    started: std::time::Instant,
    /// The window's invisible border, read once: reading it every frame costs a call into
    /// the app and DWM, and DWM may still report the previous frame during a move.
    insets: (i32, i32, i32, i32),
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
        let target = match self.saved.get(&(h as isize)).filter(|_| self.pseudo.contains(&(h as isize))) {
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
            self.motions.remove(&(h as isize));
            position(h, target);
            return;
        }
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
        let from = Rect {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        };
        if from == target {
            return;
        }
        // A window already moving keeps its border; reading it mid-move may be stale.
        let insets = match self.motions.get(&(h as isize)) {
            Some(m) => m.insets,
            None => frame_insets(h),
        };
        self.motions.insert(
            h as isize,
            Motion {
                tween: crate::motion::Tween {
                    from,
                    to: target,
                    milliseconds: self.config.animation_duration_ms,
                },
                started: std::time::Instant::now(),
                insets,
            },
        );
        start_pacing(self.main);
    }
    pub(super) unsafe fn finish_motion(&mut self, finish: bool) {
        for (key, motion) in self.motions.drain() {
            if finish && self.saved.get(&key).is_some_and(|s| s.matches(key as HWND)) {
                position(key as HWND, motion.tween.to);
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
        let saved = &self.saved;
        self.motions.retain(|&key, m| {
            let h = key as HWND;
            if !saved.get(&key).is_some_and(|s| s.matches(h)) || IsIconic(h) != 0 {
                return false;
            }
            let elapsed = m.started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
            place(h, m.tween.at(elapsed), m.insets);
            elapsed < m.tween.milliseconds
        });
        if self.motions.is_empty() {
            stop_pacing();
        }
    }
}
