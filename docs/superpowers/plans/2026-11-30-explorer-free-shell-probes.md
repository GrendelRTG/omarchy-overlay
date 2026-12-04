# Explorer-free shell probes: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Answer, with evidence, whether Omarchy Overlay can run as the Windows shell with no explorer.exe, by building the first pieces of a shell host and probing each open question in a test VM.

**Architecture:** A second binary, `OmarchyShell.exe`, in the existing crate. It is set as one VM account's per-user shell and grows one probe at a time (watchdog, tray host, app-bar host, desktop window, fonts, startup apps). Pure logic (parsers, decisions) lives in small modules with unit tests that run on Linux; Win32 parts are `#[cfg(windows)]` and are checked in the VM. Every answer goes into `docs/shell/findings.md`.

**Tech Stack:** Rust 2021, `windows-sys` 0.61 (already a dependency), `cargo xwin` with `RUSTUP_TOOLCHAIN=1.99.1`, libvirt VM "Windows 11" driven by `scripts/vm.py`.

**Spec:** `docs/superpowers/specs/2026-11-30-explorer-free-shell-design.md`

## Global Constraints

- Probes run only in the VM **"Windows 11"**, account **worktest** (standard user). Never the author's own PC or account, never the HKLM shell value. Check ListAgents before starting the VM; shut it down after each session.
- The shell is set only through `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon`, value `Shell`, in worktest's hive.
- Every probe run must be undoable from the Linux host without signing in.
- A libvirt snapshot is taken before the first probe. Snapshots are never deleted by us.
- Anything may be installed in the VM for testing.
- Must-haves: notifications, volume control, keybinds, a file manager. The overlay's own versions are fine.
- WSL (P12) is optional and never forced over a better Windows-side answer.
- No names, paths or settings from the author's private build. Public names only: `OmarchyShell`, `omarchy-shell`.
- Build checks: `cargo test`; `RUSTUP_TOOLCHAIN=1.99.1 cargo clippy --target x86_64-pc-windows-msvc -- -D warnings`; `RUSTUP_TOOLCHAIN=1.99.1 cargo xwin build --release --target x86_64-pc-windows-msvc`.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Nothing is pushed or merged into main by this plan.
- If a probe shows a must-have cannot be met either by Windows or by the overlay, stop and report to Matt before continuing.

## Review Focus

1. **The overlay crash-loops:** after two failed starts within 60 s the host starts explorer.exe and stops restarting the overlay. Test in Task 3 (`supervisor` tests).
2. **The host itself dies:** the account must still be recoverable (Task Manager via Ctrl+Shift+Esc, sign-out). Checked in Task 1 and again in Task 3's VM step with the host killed.
3. **Tray messages from 32-bit apps and older structure sizes:** the tray payload stores window and icon handles as 32-bit values and has a fixed layout; a short or unknown payload must be ignored, not crash the host. Test in Task 4 (`tray_message` tests).
4. **Apps that added tray icons before the host was ready:** the host broadcasts `TaskbarCreated` once its window exists so they add their icons again. Checked in Task 4's VM step by starting the host after a tray app.
5. **Two monitors:** the work area and the bar reservation are per monitor. Test in Task 5 (`work_area` tests with two monitor rectangles); the VM step adds a second virtual display if libvirt allows it, else it is recorded as untested.

---

### Task 1: VM safety and the shell switch (P0)

**Files:**
- Create: `scripts/shell_vm.py`
- Create: `docs/shell/findings.md`

**Interfaces:**
- Produces: `uv run python scripts/shell_vm.py {set <guest exe path>|clear|status}`. All three work whether worktest is signed in or not, using `vm.py`'s `powershell()` (runs as SYSTEM). Signed in: edit `HKU\<worktest SID>\...\Winlogon`. Signed out: `reg load HKU\OverlayProbe C:\Users\worktest\NTUSER.DAT`, edit, `reg unload`. `status` prints the current `Shell` value or `(explorer, default)`.
- Produces: `docs/shell/findings.md` with one table: `| # | Question | Answer (yes/no/partly) | Evidence | Cost to support |`, one row per P0–P12, answers empty.

- [ ] **Step 1:** Start "Windows 11" (`virsh -c qemu:///system start "Windows 11"`), confirm `vm.py --vm "Windows 11" ps 'hostname'` answers (the guest agent works). If not, record it and ask Matt.
- [ ] **Step 2:** Take a snapshot: `virsh -c qemu:///system snapshot-create-as "Windows 11" before-shell-probes "Before explorer-free shell probes"`.
- [ ] **Step 3:** Write `scripts/shell_vm.py` (imports `vm.py`'s `agent`/`powershell` with `OPTIONS.vm = "Windows 11"`).
- [ ] **Step 4:** Verify: with worktest signed out, `set C:\Windows\System32\cmd.exe` then `status` prints `C:\Windows\System32\cmd.exe`; sign worktest in with `vm.py --vm "Windows 11" keys` and confirm (screenshot via `virsh screenshot`) that only a console appears.
- [ ] **Step 5:** Verify recovery: press Ctrl+Shift+Esc from the host → Task Manager opens; Ctrl+Alt+Del → Sign out works. Then `clear` and sign in again → normal Explorer desktop.
- [ ] **Step 6:** Fill the P0 row; save screenshots under `docs/shell/evidence/p0-*.png`.
- [ ] **Step 7:** Commit `scripts/shell_vm.py docs/shell/`.

### Task 2: Quick look at Explorer-only features (P6, P7, P8 without code)

**Files:**
- Modify: `docs/shell/findings.md`

With the shell set to `cmd.exe` and then to the release `OmarchyOverlay.exe` (welcomed reset to `false` in its `config\settings.json` first), sign in as worktest and record for each item whether it works:

- [ ] **Step 1:** Keys: Win+R, Win+E, Win+X, Win+D, Alt+Tab, Win+Tab, and the overlay's own binds (Super+Enter, Super+Space, workspace keys). Check the overlay log for shell-hook events (`RegisterShellHookWindow` success).
- [ ] **Step 2:** Notifications: `New-BurntToastNotification` is not installed, so send a toast with the built-in WinRT API from PowerShell (`[Windows.UI.Notifications.ToastNotificationManager]`, app id of PowerShell); open the notification center (Win+N).
- [ ] **Step 3:** Volume and brightness keys (`vm.py keys KEY_VOLUMEUP`): does the level change (read the master volume before and after with a small PowerShell Core Audio call), and does any pop-up show? Network and Quick Settings flyouts (Win+A), `start ms-settings:`, a UAC prompt (`Start-Process cmd -Verb RunAs`), lock (Win+L), sleep.
- [ ] **Step 4:** Fill P6, P7, P8 rows with "Windows: works/broken" and "Overlay version possible: yes/no/unknown" for each must-have. **Gate:** if notifications or volume are broken by Windows and an overlay version looks impossible, stop and report to Matt.
- [ ] **Step 5:** `shell_vm.py clear`; commit findings and evidence.

### Task 3: `OmarchyShell.exe` with its watchdog (P0, part 3)

**Files:**
- Modify: `Cargo.toml` (add `[[bin]] name = "OmarchyShell"`, `path = "src/shell_host/main.rs"`)
- Create: `src/shell_host/main.rs` (Windows entry; on Linux a `main` that only exists for tests)
- Create: `src/shell_host/supervisor.rs` (pure)
- Create: `src/shell_host/log.rs` (append lines to `%LOCALAPPDATA%\OmarchyShell\shell.log`)

**Interfaces:**
- Produces: `pub enum Action { StartOverlay, StartExplorer, Wait }` and `pub fn decide(failures: &[u64], now: u64) -> Action` in `supervisor.rs`, times in seconds. Rule from the spec: two overlay exits within 60 s of each other → `StartExplorer`; otherwise `StartOverlay`.
- Produces: `fn log(line: &str)` used by every later task.
- The host finds `OmarchyOverlay.exe` next to its own exe. It runs a message loop on its main thread (later tasks add windows to it) and supervises the overlay from a second thread with `WaitForSingleObject` on the process handle.

- [ ] **Step 1: Write the failing tests** in `supervisor.rs`:

```rust
#[test] fn first_start_starts_the_overlay() { assert_eq!(decide(&[], 0), Action::StartOverlay); }
#[test] fn one_crash_restarts() { assert_eq!(decide(&[100], 130), Action::StartOverlay); }
#[test] fn two_crashes_within_a_minute_fall_back() { assert_eq!(decide(&[100, 150], 150), Action::StartExplorer); }
#[test] fn crashes_far_apart_keep_restarting() { assert_eq!(decide(&[100, 400], 400), Action::StartOverlay); }
```

- [ ] **Step 2:** `cargo test --bin OmarchyShell` → fails (no `decide`).
- [ ] **Step 3:** Implement `decide`, `log`, and the Windows `main` (start overlay, wait, record exit time, act on `decide`; also start Explorer if the host's own startup fails before the overlay starts). Remove `Wait` if no caller needs it.
- [ ] **Step 4:** `cargo test` passes; clippy clean; release build produces `OmarchyShell.exe`.
- [ ] **Step 5 (VM):** push both exes to `C:\Users\worktest\OmarchyShell\`, `shell_vm.py set` the host, sign in: overlay runs, `shell.log` shows the start. Kill the overlay twice quickly (`vm.py ps 'Stop-Process -Name OmarchyOverlay'`) → Explorer appears. Kill the host itself → record what the account is left with and that Task Manager still recovers it.
- [ ] **Step 6:** Fill P0 (part 3); `shell_vm.py clear`; commit.

### Task 4: Tray host (P2)

**Files:**
- Create: `src/shell_host/tray_message.rs` (pure parser)
- Create: `src/shell_host/tray.rs` (Windows: the `Shell_TrayWnd` window)
- Modify: `src/shell_host/main.rs`

**Interfaces:**
- Produces: `pub struct TrayIcon { pub window: u32, pub id: u32, pub flags: u32, pub callback: u32, pub icon: u32, pub tip: String, pub guid: Option<[u8; 16]> }`, `pub enum TrayCommand { Add, Modify, Delete, SetFocus, SetVersion }`, `pub fn parse(data: &[u8]) -> Option<(TrayCommand, TrayIcon)>` for `WM_COPYDATA` with `dwData == 1`.
- Layout (verify against ManagedShell's `NativeMethods.Shell` / `SHELLTRAYDATA` before coding): `u32 signature == 0x34753423`, `u32 message` (NIM_ADD 0 … NIM_SETVERSION 4), then the 32-bit `NOTIFYICONDATAW`: `u32 cbSize, u32 hWnd, u32 uID, u32 uFlags, u32 uCallbackMessage, u32 hIcon, [u16;128] szTip, u32 dwState, u32 dwStateMask, [u16;256] szInfo, u32 uTimeoutOrVersion, [u16;64] szInfoTitle, u32 dwInfoFlags, [u8;16] guidItem, u32 hBalloonIcon`.
- The host keeps a `Vec<TrayIcon>` and logs every change. Showing icons in the overlay's bar is phase B; this task only proves they arrive and that a click can be sent back (`PostMessageW(window, callback, id, WM_LBUTTONUP)` for version < 4).

- [ ] **Step 1: Write the failing tests** in `tray_message.rs`, building byte buffers in the test:
  - `parses_an_add_with_tip`: signature, message 0, hWnd 0x1234, uID 7, tip "Probe" → `(Add, TrayIcon { window: 0x1234, id: 7, tip: "Probe", .. })`.
  - `rejects_a_wrong_signature` → `None`.
  - `rejects_a_short_buffer` (20 bytes) → `None`.
  - `reads_the_guid_only_when_nif_guid_is_set` (flag 0x20).
- [ ] **Step 2:** `cargo test --bin OmarchyShell tray_message` → fails.
- [ ] **Step 3:** Implement `parse`; then `tray.rs`: register class `Shell_TrayWnd`, create a hidden top-level window, handle `WM_COPYDATA` (`dwData` 1 → parse; 3, icon rect requests → return a rect at the bar; 0, app-bar → hand to Task 5's handler, until then return 0), and broadcast `RegisterWindowMessageW("TaskbarCreated")` with `SendNotifyMessageW(HWND_BROADCAST, …)` once created.
- [ ] **Step 4:** Tests pass; clippy clean; release build.
- [ ] **Step 5 (VM):** a PowerShell `System.Windows.Forms.NotifyIcon` script plus two real tray apps installed with winget (`Microsoft.PowerToys` and `voidtools.Everything`): start one before the host and one after; `shell.log` shows Add/Modify/Delete for both; a logged click opens the app's menu or window. Fill P2.
- [ ] **Step 6:** Commit.

### Task 5: App-bar host and work area (P3)

**Files:**
- Create: `src/shell_host/work_area.rs` (pure)
- Create: `src/shell_host/appbar.rs` (Windows)
- Modify: `src/shell_host/tray.rs` (route `dwData == 0`)

**Interfaces:**
- Produces: `pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }`, `pub enum Edge { Left, Top, Right, Bottom }`, `pub fn work_area(monitor: Rect, bars: &[(Edge, i32)]) -> Rect` (each bar's thickness taken off its edge) and `pub fn place(monitor: Rect, taken: &[(Edge, i32)], edge: Edge, thickness: i32) -> Rect` (the rect a new bar gets, inside what earlier bars left).
- The app-bar payload layout (`APPBARMSGDATAV3`) is taken from ManagedShell; handle `ABM_NEW, ABM_REMOVE, ABM_QUERYPOS, ABM_SETPOS, ABM_GETSTATE, ABM_GETTASKBARPOS`; after each change call `SystemParametersInfoW(SPI_SETWORKAREA, …)` per monitor and notify bars with their callback message (`ABN_POSCHANGED`).

- [ ] **Step 1: Write the failing tests:**
  - `a_top_bar_takes_its_height`: monitor 0,0,1920,1080, `[(Top, 30)]` → 0,30,1920,1080.
  - `two_bars_stack`: `place` for a second top bar of 20 → 0,30,1920,50.
  - `per_monitor`: second monitor 1920,0,3840,1080 with no bars → unchanged.
- [ ] **Step 2:** Run → fails. **Step 3:** Implement. **Step 4:** Tests, clippy, build.
- [ ] **Step 5 (VM):** host + overlay: the overlay's bar appears (no "refused the top bar reservation" in its log); a maximized Notepad stops below the bar; overlay tiles respect it. Try a second display (`virsh` video heads) and record. Fill P3; commit.

### Task 6: Desktop window and wallpaper (P4)

**Files:**
- Create: `src/shell_host/desktop.rs` (Windows)

**Interfaces:**
- Produces: a bottom-most, full-virtual-screen window of class `Progman` that paints the image from `SystemParametersInfoW(SPI_GETDESKWALLPAPER)` (and repaints on `WM_SETTINGCHANGE`); then tries `SetShellWindow(hwnd)` (user32 export, loaded with `GetProcAddress`; log the result).

- [ ] **Step 1:** Implement (no unit test: all Win32; the pure part is "scale image to monitor", reuse the overlay's existing wallpaper fit if it has one).
- [ ] **Step 2 (VM):** with welcomed reset: wallpaper shows; `GetShellWindow()` (check from a PowerShell P/Invoke) is non-zero after the call; the overlay's menu opens on first run; the overlay's elevated → unelevated launches (`src/launch_unelevated.rs`, which uses the shell window's process) start apps. Fill P4; commit.

### Task 7: Per-user fonts (P5)

**Files:**
- Create: `src/shell_host/fonts.rs`

**Interfaces:**
- Produces: `pub fn font_paths(values: &[(String, String)], local_fonts: &Path) -> Vec<PathBuf>` (pure: registry value data that is a bare file name resolves under `%LOCALAPPDATA%\Microsoft\Windows\Fonts`; full paths stay), and a Windows `load()` that reads `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts`, calls `AddFontResourceExW(path, 0, null)` for each, then broadcasts `WM_FONTCHANGE`.

- [ ] **Step 1: Failing tests:** `bare_names_resolve_to_the_user_font_folder`, `full_paths_are_kept`.
- [ ] **Step 2–4:** Run → fail; implement; pass, clippy, build.
- [ ] **Step 5 (VM):** install JetBrainsMono Nerd Font for worktest only (Windows Settings per-user install), then with the host: bar and Terminal show it. Fill P5; commit.

### Task 8: Startup apps (P1)

**Files:**
- Create: `src/shell_host/startup.rs`

**Interfaces:**
- Produces: `pub fn startup_entries(run: &[(String, String)], run_once: &[(String, String)], folder: &[PathBuf], disabled: &[String]) -> Vec<String>` (pure: order RunOnce, Run, Startup folder; skip names disabled in `…\Explorer\StartupApproved`), and Windows code that reads HKCU and HKLM `Run`/`RunOnce`, both Startup folders and `StartupApproved`, starts each, and deletes consumed HKCU `RunOnce` values.

- [ ] **Step 1: Failing tests:** `run_once_runs_first`, `disabled_entries_are_skipped`.
- [ ] **Step 2–4:** Run → fail; implement; pass, clippy, build.
- [ ] **Step 5 (VM):** list what a normal sign-in starts (Task Manager's Startup tab / `Get-CimInstance Win32_StartupCommand`) vs what the host started; check whether any app waits for Explorer (e.g. OneDrive) and log it. Fill P1; commit.

### Task 9: Must-haves the overlay may have to provide (P7, P8 follow-up)

**Files:**
- Modify: `docs/shell/findings.md` (and probe code under `src/shell_host/` only if a test needs it)

- [ ] **Step 1:** If Windows' toasts did not show in Task 2: probe `Windows.UI.Notifications.Management.UserNotificationListener` from an unpackaged exe (expected to need package identity) and from a sparse-package identity; record whether the overlay could read other apps' notifications and show them itself.
- [ ] **Step 2:** If the volume keys did nothing in Task 2: check that the overlay's own low-level keyboard hook sees `VK_VOLUME_UP/DOWN/MUTE` and can set the level through Core Audio (the overlay already has the endpoint code for its card).
- [ ] **Step 3:** Fill P7 and P8 with the overlay-side answer. Gate as in Task 2. Commit.

### Task 10: File manager and session events (P9, P10)

- [ ] **Step 1:** With the host as shell: `explorer.exe C:\` — does a folder window open, and does Explorer stay a plain app (no taskbar, no desktop)? Repeat after closing it. File dialogs in Notepad (Open/Save).
- [ ] **Step 2:** If Explorer takes over or fails: install the Files app (`winget install Files-Community.Files`) and repeat.
- [ ] **Step 3:** Sign out, restart and shut down from the overlay menu; display scale change; a second user signed in with Explorer at the same time (fast user switching to Matt).
- [ ] **Step 4:** Fill P9, P10; commit.

### Task 11: Cost (P11) and WSL (P12)

- [ ] **Step 1:** For worktest with Explorer and with the host: time from pressing Enter at sign-in to the overlay's bar drawn (overlay log timestamps vs `vm.py keys` time), and total committed memory 60 s after sign-in (`Get-Counter '\Memory\Committed Bytes'`), three runs each; record medians.
- [ ] **Step 2 (optional):** `wsl --install -d Ubuntu --no-launch` as Matt (admin) on "Windows 11"; then as worktest with the host: `wsl.exe -e true`, a WSLg app (`gedit` or `nautilus`) window appears and the overlay tiles it. Record; don't pursue if it is worse than the Windows-side answer.
- [ ] **Step 3:** Fill P11, P12; commit.

### Task 12: Recommendation

**Files:**
- Modify: `docs/shell/findings.md` (add a "Recommendation" section)

- [ ] **Step 1:** Write the recommendation: explorer-free (with the phase B work list and its size) or hide Explorer, with the reasons taken from the table.
- [ ] **Step 2:** `shell_vm.py clear`, shut the VM down, commit, and report to Matt. Phase B gets its own plan after Matt decides.
