# Shell Mode Switch, Explorer on Demand and Extras (Phase B, plan 3 of 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A user can turn shell mode on and off from the overlay's menu or the installer, and uninstall or `--recover` always puts Explorer back. Settings and Store apps open in shell mode by borrowing Explorer for a few seconds. App bars, wallpaper and fonts behave as they do under Explorer.

**Architecture:**
- **The `Shell` value** (`HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell`) is read and written only by a new overlay module, `src/shell_value.rs`.
  - It only ever deletes a value that names `OmarchyShell.exe`, and it never writes from an elevated process, because an elevated process's HKCU can belong to a different account.
- **Explorer on demand:**
  - The overlay sends Settings pages and packaged Store apps to the host as `WM_COPYDATA` instead of launching them.
  - The host closes its desktop and tray windows, starts Explorer, waits until Explorer holds the shell window, opens the target, then asks Explorer to exit.
  - B1 showed that Windows starts the registered shell again when the shell window's owner dies. So the old host hands over to that new host and exits, and only takes the shell back itself if no new host appears.
- **App bars, wallpaper and fonts** are host changes plus small overlay branches. Each is gated on `binds::shell_mode()`.
- **Pure logic, no Win32**, lives in files with Linux unit tests:
  - `work_area.rs`, `explorer_visit.rs`, `wallpaper.rs`
  - the two shared files `shell_request.rs` and `shell_wallpaper.rs`, which both programs compile through `#[path]`, as they already do for `tray_list.rs`.

**Tech Stack:**
- Rust 1.99.1.
- `windows-sys` 0.61. Add the feature `Win32_Storage_Packaging_Appx` for the package lookups in Task 7.
- `serde_json`.
- The libvirt VM "Windows 11", driven through `scripts/vm.py` and `scripts/shell_vm.py`.

**Spec:**
- `docs/superpowers/specs/2026-11-30-explorer-free-shell-design.md` (the Phase B outline).
- `docs/shell/findings.md`: P3, P4, P5, P8 and P13, and Phase B work-list items 2, 7, 9, 10 and 13.

**Other plans:**
- **B1 and B2 (done):** volume keys, Super+E, Super+R, the watchdog, startup apps, the tray in the bar, notifications, Quick Settings.
- **Item 11:** a hardware test day for Matt (second monitor, admin account, OneDrive, WSL 2).

**After this plan (decided with Matt, not tasks here):**
- Make a new branch from main and run `git merge --squash explorer-free-shell`. Compress `docs/shell/evidence/*.png` losslessly on that branch (vet `oxipng` before installing it).
- Open one PR for B1+B2+B3 with the videos attached. Never push `explorer-free-shell` itself: its history holds the mp4s.

## Global Constraints

- **Branch and worktree:** branch `explorer-free-shell`, worktree `/home/matt/Projects/omarchy-overlay-explorer-free`. Don't push or merge.
- **Checks:**
  - `RUSTUP_TOOLCHAIN=1.99.1 cargo test`. Today it passes 206 (overlay) + 37 (host). Counts only grow.
  - `RUSTUP_TOOLCHAIN=1.99.1 cargo clippy --target x86_64-pc-windows-msvc --bins -- -D warnings`.
  - Release builds of both programs: `cargo xwin build --release --target x86_64-pc-windows-msvc`.
- **Normal mode is unchanged.** Under Explorer the overlay behaves exactly as before. New behaviour is gated on `binds::shell_mode()`. The only exceptions are the menu's Shell mode row and the install, uninstall and `--recover` changes, which exist to switch modes.
- **Registry safety:**
  - Never write the HKLM shell value.
  - Never delete or overwrite a `Shell` value that names anything other than `OmarchyShell.exe`.
  - Never write HKCU from an elevated process.
- **VM rules:**
  - Work only in the VM **"Windows 11"**, as the worktest account.
  - Never touch "Windows 11 Test" (Orbit's VM), Matt's laptop, the author's own account, or the HKLM shell value.
  - Check ListAgents before starting the VM.
  - When done, run `shell_vm.py clear` and shut the VM down.
  - Never save or record the sign-in screen: the account picture is a personal photo.
- **Evidence:**
  - Screenshots go in `docs/shell/evidence/`, named `b3-*`.
  - Videos go in `~/Videos/omarchy-overlay/shell-evidence/` and never into git.
  - Blur private items: File Explorer's folder pins and names, the app grid's dev entries, and the Start menu's account name.
  - Use a stock theme and background.
- **AGENTS.md:** no names, paths or settings from the author's private build.
- **Commits** end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Python** runs as `uv run python`.

## Review Focus

1. **The host exe is missing after shell mode was turned on.** This happens when a zip folder is moved or deleted, or when another account on the same PC uninstalls a machine-wide copy. Expected: sign-in still reaches a usable desktop, or the README says exactly how to recover (Ctrl+Alt+Del, Task Manager, Run `explorer.exe`, then RECOVER.cmd). (Task 2 probe step decides which.)
2. **Explorer never takes the shell, or never leaves it, during a visit.** Expected: within about 25 s the bar, desktop and tray are back, and there are never two hosts running with windows. (Task 8 `tick` timeout tests, plus a VM step.)
3. **A File Explorer window (Super+E) is open when a visit starts.** Expected: Settings still opens, and that window stays open. Only the Explorer that held the shell window is ended. (Task 8 VM step.)
4. **Startup apps and tray icons across a visit.** Expected: no startup app starts twice. Tray icons come back to the bar within about 2 s of the new host appearing. (Task 8 VM step.)
5. **The overlay runs elevated.** Expected: the menu toggle refuses with a clear message and changes nothing. The installer writes the value only from its unelevated copy. (Task 1 `turning_on_is_refused_when_unsafe` test, Task 2 step.)

---

### Task 1: The Shell value and `--recover` (item 2, core)

**Files:**
- Create: `src/shell_value.rs`
- Modify: `src/main.rs` (declare the module next to the others)
- Modify: `src/windows.rs` (the explicit `--recover` command path near lines 955–1027, not the start-up `recovery::recover` call)

**Interfaces:**
- Produces:
  - `pub enum ShellValue { Explorer, Ours, Other(String) }` (derive `Debug, PartialEq`).
  - `pub fn classify(value: Option<&str>) -> ShellValue`:
    - **Explorer:** missing, empty, or a file name of `explorer.exe`.
    - **Ours:** a file name of `OmarchyShell.exe` in any folder, quoted or not.
    - **Other:** anything else. Compare case-insensitively, and split the file name on `\` and `/` by hand, as `startup::startup_entries` does, because the tests run on Linux.
  - `pub fn value_for(host: &Path) -> String`: the host path in double quotes.
  - `pub fn enable_refusal(state: &ShellValue, host_exists: bool, elevated: bool) -> Option<String>`: `None` means it may be written.
  - Windows only: `pub fn read() -> Option<String>`, `pub fn enable(host: &Path) -> Result<(), String>`, and `pub fn clear() -> Result<bool, String>`. `clear` deletes the value only when `classify(read())` is `Ours`, and returns whether it deleted.

- [ ] **Step 1: Write the failing tests** in `src/shell_value.rs`:

```rust
#[test]
fn the_value_is_read_as_explorer_ours_or_other() {
    assert_eq!(classify(None), ShellValue::Explorer);
    assert_eq!(classify(Some("")), ShellValue::Explorer);
    assert_eq!(classify(Some("explorer.exe")), ShellValue::Explorer);
    assert_eq!(classify(Some(r"C:\Windows\Explorer.EXE")), ShellValue::Explorer);
    assert_eq!(classify(Some(r#""C:\Program Files\Omarchy Overlay\OmarchyShell.exe""#)), ShellValue::Ours);
    assert_eq!(classify(Some(r"C:\Users\a\Tools\omarchyshell.exe")), ShellValue::Ours);
    assert_eq!(classify(Some("cmd.exe")), ShellValue::Other("cmd.exe".into()));
}

#[test]
fn turning_on_is_refused_when_unsafe() {
    assert_eq!(enable_refusal(&ShellValue::Explorer, true, false), None);
    assert_eq!(enable_refusal(&ShellValue::Ours, true, false), None, "turning on again re-writes the path");
    assert!(enable_refusal(&ShellValue::Explorer, false, false).unwrap().contains("OmarchyShell.exe"));
    assert!(enable_refusal(&ShellValue::Explorer, true, true).unwrap().contains("administrator"));
    assert!(enable_refusal(&ShellValue::Other("cmd.exe".into()), true, false).unwrap().contains("cmd.exe"));
}

#[test]
fn the_value_quotes_the_host_path() {
    assert_eq!(value_for(Path::new(r"C:\P Q\OmarchyShell.exe")), r#""C:\P Q\OmarchyShell.exe""#);
}
```

- [ ] **Step 2: Run them.** `RUSTUP_TOOLCHAIN=1.99.1 cargo test --bin OmarchyOverlay shell_value` should FAIL to compile, because the module doesn't exist yet.
- [ ] **Step 3: Implement** the pure functions. Use these refusal texts:
  - Host missing: "OmarchyShell.exe is not next to OmarchyOverlay.exe, so shell mode cannot start. Reinstall or unzip the full release."
  - Elevated: "Omarchy Overlay is running as administrator. Turn shell mode on from a normal copy, so it is set for your own account."
  - Other: "Your Windows shell is set to {value}. Omarchy Overlay will not replace another program's shell setting."
- [ ] **Step 4: Implement the Windows part.** Open the key with `RegCreateKeyExW` and write `Shell` as `REG_SZ` with `RegSetValueExW`. Delete with `RegDeleteValueW`. Log every write and delete.
- [ ] **Step 5: `--recover` clears it.**
  - In the explicit `--recover` CLI path, call `shell_value::clear()` before the existing recovery.
  - Add one line to its report:
    - after a delete: "Windows will start Explorer again at your next sign-in."
    - after an error: the error text.
  - The start-up `recovery::recover` call must not clear it.
- [ ] **Step 6: Run the tests again.** The same command should PASS. Then run the full `cargo test` and clippy.
- [ ] **Step 7: Commit.** `git commit -m "Shell mode: read, set and clear the Winlogon Shell value; --recover clears it"`

### Task 2: Installer, uninstall, packaging and the menu toggle (item 2, switches)

**Files:**
- Modify: `src/install_files.rs` (`EXTRAS`, plus a test)
- Modify: `scripts/package.py` (add the host exe to both zips and the self-test)
- Modify: `src/windows.rs` (`install_command`: the `--shell` flag, and clearing before elevating for `--uninstall`)
- Modify: `src/install.rs` (`remove`)
- Modify: `src/commands.rs` (table, lines 16–82), `src/command_run.rs` (`run_builtin`), and `config/examples/menu.json` (the Toggle submenu, id `toggle`)

**Interfaces:**
- Consumes: `shell_value::{classify, read, enable, clear, enable_refusal, value_for}` from Task 1. Elevation comes from `crate::launch_unelevated::process_elevated()`.
- Produces:
  - Builtin command `toggle-shell`.
  - CLI `--install --shell`.
  - The release zips contain `OmarchyShell.exe`.

- [ ] **Step 1: Write the failing test.** In `install_files.rs`, add `an_install_copies_the_shell_host`. Build it from the "unzipped release" fixture near line 378, plus a written `OmarchyShell.exe`. After the install, the installed names include `"OmarchyShell.exe"`.
- [ ] **Step 2: Run it.** `cargo test --bin OmarchyOverlay an_install_copies_the_shell_host` should FAIL, because `OmarchyShell.exe` is not copied.
- [ ] **Step 3: Implement.**
  - Add `"OmarchyShell.exe"` to `EXTRAS`, making it a 4-element array. Extras are copied when present, so older zips still install.
  - In `package.py`:
    - The host is the sibling of the overlay exe: `exe.with_name('OmarchyShell.exe')`. Fail clearly if it is missing.
    - Write it into both zips.
    - Add it to the `common` set in the self-test, and have the self-test create a fake one.
- [ ] **Step 4: Run it.** The same test should PASS, and `uv run python scripts/package.py --selftest` (or the script's existing self-test entry) should pass.
- [ ] **Step 5: Uninstall clears the value.**
  - In `install_command`, in the unelevated copy, before `install::elevate`, call `shell_value::clear()` for `--uninstall`. If it fails, show the error and return 1 without elevating. Files are never removed while the value still points at them.
  - In `install::remove`, call `clear()` first as well. It runs elevated, so it only covers runs started from an elevated prompt.
- [ ] **Step 6: `--install --shell`.**
  - The unelevated copy acts after `install::elevate` returns 0. It computes `install::install_dir().join("OmarchyShell.exe")`, checks `enable_refusal`, and calls `enable`. It reports "Shell mode is on. It starts at your next sign-in." or the refusal.
  - When already elevated at the start, skip it and say why, using the elevated refusal text.
  - Update the `install_command` doc comment and the comment in `packaging/INSTALL.cmd`.
- [ ] **Step 7: The menu toggle.**
  - Add `toggle-shell` to the commands table in the same form as its neighbours.
  - Add a row to the Toggle submenu: `{ "label": "Shell mode", "icon": "F108", "command": "toggle-shell" }`.
  - `run_builtin` handles `toggle-shell`:
    - Read `classify(read())`.
    - **Turning on:** check `enable_refusal(state, exe_dir.join("OmarchyShell.exe").exists(), process_elevated())`. Then ask Yes/No with the `MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2` pattern from `windows.rs:548`: "Use Omarchy Overlay as your Windows shell? From your next sign-in, Explorer's taskbar, Start menu and desktop don't load. Settings and Store apps open by starting Explorer for a few seconds. Windows starts OmarchyShell.exe from {folder}, so keep that folder where it is. To undo, turn this off here or run RECOVER.cmd." On Yes, call `enable`.
    - **Turning off:** ask "Go back to Explorer as your Windows shell? It takes effect at your next sign-in." On Yes, call `clear`.
    - **Other:** show the Other refusal.
    - After a change, ask "Sign out now?". Yes runs the existing `sign-out` builtin.
  - The test `built_in_menu_matches_the_laptop_and_every_target_exists` must still pass: submenu rows may be added.
- [ ] **Step 8: Run all checks.** Full `cargo test`, clippy, and both release builds.
- [ ] **Step 9: Probe the missing host (Review Focus 1) in the VM.**
  - Run `shell_vm.py set 'C:\Users\worktest\NoSuchFolder\OmarchyShell.exe'`, then `signin`.
  - Take a screenshot only after sign-in has finished: `b3-probe-missing-host.png`. Then `shell_vm.py clear`.
  - Record the result in the ledger as a ruling:
    - **Windows falls back to Explorer:** nothing more is needed.
    - **The screen stays black:** the elevated `install::remove` also clears the value under every loaded `HKEY_USERS\<SID>` hive (accounts that are signed in). The README recovery steps in Task 9 cover the rest.
- [ ] **Step 10: Check the switches in the VM.**
  - Build the zip with `package.py` and run `INSTALL.cmd --shell` from worktest's normal prompt. Expected: `shell_vm.py status` shows the quoted Program Files path. Screenshot: `b3-install-shell.png`.
  - Sign in. Expected: the host is the shell.
  - Use menu Toggle › Shell mode to turn it off and answer Yes to signing out. Expected: Explorer comes back. Screenshot of the question: `b3-toggle-off.png`.
  - Turn it on from the menu and sign out. Expected: the host is back.
  - Uninstall. Expected: `status` is `explorer` before the files are gone.
  - Run RECOVER.cmd with the value set. Expected: the value is cleared.
- [ ] **Step 11: Commit.** `git commit -m "Shell mode: switch it from the menu and the installer; uninstall clears it; ship OmarchyShell.exe"`

### Task 3: Auto-hide app bars (item 7, part 1)

**Files:**
- Modify: `src/shell_host/work_area.rs` (pure bookkeeping and tests)
- Modify: `src/shell_host/appbar.rs` (`message`: messages 7, 8, 11 and 12; `ABM_REMOVE`; the dead-bar drop)
- Create: `tests/windows-shell-appbar.ps1` (VM check)

**Interfaces:**
- Produces, in `work_area.rs`:
  - `pub struct AutoHide { pub window: u32, pub edge: Edge, pub monitor: Rect }`
  - `pub fn set_auto_hide(list: &mut Vec<AutoHide>, window: u32, edge: Edge, monitor: Rect, on: bool) -> bool`
  - `pub fn auto_hide_bar(list: &[AutoHide], edge: Edge, monitor: Rect) -> u32`, which returns 0 when there is none.

- [ ] **Step 1: Write the failing test** in `work_area.rs`:

```rust
#[test]
fn one_auto_hide_bar_per_edge_per_monitor() {
    let left = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    let right = Rect { left: 1920, top: 0, right: 3840, bottom: 1080 };
    let mut list = Vec::new();
    assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, true));
    assert!(!set_auto_hide(&mut list, 8, Edge::Bottom, left, true), "the edge is taken");
    assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, true), "the owner may claim it again");
    assert!(set_auto_hide(&mut list, 8, Edge::Bottom, right, true), "another monitor's edge is free");
    assert!(!set_auto_hide(&mut list, 8, Edge::Bottom, left, false), "only the owner may let go");
    assert_eq!(auto_hide_bar(&list, Edge::Bottom, left), 7);
    assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, false));
    assert_eq!(auto_hide_bar(&list, Edge::Bottom, left), 0);
}
```

- [ ] **Step 2: Run it.** `cargo test --bin OmarchyShell one_auto_hide` should FAIL, because the items don't exist yet.
- [ ] **Step 3: Implement** the two functions. Derive `PartialEq` on `Edge` if it lacks it.
- [ ] **Step 4: Wire it into `appbar::message`.**
  - Keep a thread-local `AUTO_HIDE: RefCell<Vec<AutoHide>>` next to `BARS`.
  - `ABM_GETAUTOHIDEBAR` (7) and `ABM_SETAUTOHIDEBAR` (8) use the primary monitor (`MonitorFromPoint` at 0,0). The EX versions (11, 12) use `monitor_of(rc)`. The edge comes from offset 12 and `lParam` from offset 32 (see the layout comment at line 6).
  - GET returns the window as an `LRESULT`. SET returns 1 or 0.
  - `ABM_REMOVE` and the dead-bar drop also remove the window's auto-hide entries.
  - Auto-hide bars reserve no work area.
  - Update the comment at line 77 so it lists only what is still refused: `ABM_SETSTATE`, `ABM_GETTASKBARPOS`.
- [ ] **Step 5: Run the tests again.** The same command should PASS, plus the full `cargo test`.
- [ ] **Step 6: Check in the VM.**
  - Write `tests/windows-shell-appbar.ps1`. It uses `Add-Type` for `SHAppBarMessage` and creates two hidden forms.
    - The first `ABM_NEW` plus `ABM_SETAUTOHIDEBAR` at the bottom gets 1. The second gets 0.
    - `ABM_GETAUTOHIDEBAR` returns the first form's handle.
    - After the first form's `ABM_REMOVE`, the second's SET gets 1.
  - Run it under the host through `scripts/vm.py`. Expected: PASS lines, and `shell.log` shows the claims.
- [ ] **Step 7: Commit.** `git commit -m "Shell host: auto-hide app bars, one per edge per monitor"`

### Task 4: Full-screen apps and display changes (item 7, part 2)

**Files:**
- Modify: `src/shell_host/work_area.rs` (pure functions and tests)
- Modify: `src/shell_host/appbar.rs` (`check_full_screen`, `display_changed`, and clearing its lists on close)
- Modify: `src/shell_host/tray.rs` (a `FULL` timer of 500 ms, and `WM_DISPLAYCHANGE`)
- Modify: `src/shell_host/desktop.rs` (`repaint` must also resize the window to the new virtual screen, if it doesn't already)

**Interfaces:**
- Produces, in `work_area.rs`:
  - `pub fn full_screen_monitor(window: Rect, monitors: &[Rect]) -> Option<Rect>`: the monitor the window covers completely.
  - `pub fn full_screen_notices(before: Option<Rect>, now: Option<Rect>) -> Vec<(Rect, bool)>`: the monitors to tell, and whether full screen started there.
- Produces, in `appbar.rs`: `pub fn check_full_screen()` and `pub fn display_changed()`, both called on the tray thread.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn a_window_is_full_screen_when_it_covers_its_monitor() {
    let a = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    let b = Rect { left: 1920, top: 0, right: 3840, bottom: 1080 };
    assert_eq!(full_screen_monitor(a, &[a, b]), Some(a));
    assert_eq!(full_screen_monitor(Rect { left: -8, top: -8, right: 1928, bottom: 1088 }, &[a, b]), Some(a));
    assert_eq!(full_screen_monitor(Rect { left: 0, top: 30, right: 1920, bottom: 1080 }, &[a, b]), None, "a maximized window is not full screen");
    assert_eq!(full_screen_monitor(b, &[a, b]), Some(b));
}

#[test]
fn bars_hear_when_full_screen_starts_and_ends() {
    let a = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    let b = Rect { left: 1920, top: 0, right: 3840, bottom: 1080 };
    assert_eq!(full_screen_notices(None, Some(a)), vec![(a, true)]);
    assert_eq!(full_screen_notices(Some(a), Some(b)), vec![(a, false), (b, true)]);
    assert_eq!(full_screen_notices(Some(a), None), vec![(a, false)]);
    assert!(full_screen_notices(Some(a), Some(a)).is_empty());
}
```

- [ ] **Step 2: Run them.** `cargo test --bin OmarchyShell full_screen` should FAIL, because the functions don't exist yet.
- [ ] **Step 3: Implement** the pure functions.
- [ ] **Step 4: Implement `check_full_screen`.**
  - The window to check is the foreground window's `GetWindowRect`. Skip it, so that nothing counts, when:
    - it is null or minimized;
    - it is the shell window;
    - its class is `Progman` or `WorkerW`;
    - its process is the host or the overlay (the overlay is found through its `OmarchyOverlay.Main` window).
  - Keep the last result in a thread-local cell. For each notice, post `ABN_FULLSCREENAPP` with `lParam` 1 or 0 to every bar whose `MonitorFromWindow` monitor rect equals the notice's rect. Log "full screen on/off {rect}".
  - Run it from a `FULL` timer of 500 ms on the tray window.
- [ ] **Step 5: Implement `display_changed`.**
  - Clear every bar's `placed` and the full-screen cell, then call `update(0)`. That resets each monitor's work area and posts `ABN_POSCHANGED` to every bar, so each places itself again.
  - The tray `window_proc` calls it on `WM_DISPLAYCHANGE`.
  - Make sure `desktop::repaint` moves its window to the new `virtual_screen()`.
- [ ] **Step 6: Run the tests again.** The same command should PASS, plus the full `cargo test`.
- [ ] **Step 7: Check in the VM, under the host.**
  - Open a borderless maximized PowerShell form (`FormBorderStyle None`, `WindowState Maximized`). Expected: the overlay's bar goes behind it within about 0.5 s, and `shell.log` shows "full screen on". Close the form. Expected: the bar is back on top. Screenshot: `b3-full-screen.png`.
  - Change the resolution to 1280×720 with a `ChangeDisplaySettingsExW` `Add-Type` snippet, then change it back. Expected: the bar spans the new width each time, the work area becomes 0,30–1280,720, and the desktop fills the screen. Screenshot: `b3-display-change.png`.
- [ ] **Step 8: Commit.** `git commit -m "Shell host: tell app bars about full-screen apps; re-place bars after a display change"`

### Task 5: Wallpaper styles and per-monitor pictures (item 9)

**Files:**
- Create: `src/shell_host/wallpaper.rs` (pure: `Style`, `style`, `placements`)
- Modify: `src/shell_host/work_area.rs` (add `contain`, next to `cover`)
- Create: `src/shell_wallpaper.rs` (shared, pure). Include it in both programs: `#[path = "../shell_wallpaper.rs"] mod shell_wallpaper;` in `src/shell_host/main.rs`, and `mod shell_wallpaper;` in `src/main.rs`.
- Modify: `src/shell_host/desktop.rs` (`draw_wallpaper`, and repainting on the registered message)
- Modify: `src/shell_host/appbar.rs` (`pub fn monitor_devices() -> Vec<(String, Rect)>`)
- Modify: `src/appearance_effects.rs` (the shell-mode backend for `apply_monitor_wallpaper` and `restore_monitor_wallpapers`; `set_wallpaper` clears the map)

**Interfaces:**
- Produces, in `wallpaper.rs`:
  - `pub enum Style { Center, Tile, Stretch, Fit, Fill, Span }`
  - `pub fn style(wallpaper_style: &str, tile: &str) -> Style`
  - `pub fn placements(style: Style, picture: (i32, i32), monitor: Rect, screen: Rect) -> Vec<Rect>`. For `Tile` it returns `[monitor]`, the area a texture brush fills.
- Produces, in `shell_wallpaper.rs`:
  - `pub const FILE: &str = "wallpapers.json";`, which lives in `%LOCALAPPDATA%\OmarchyShell\`.
  - `pub const CHANGED: &str = "OmarchyShell.WallpaperChanged";`, a registered message.
  - `pub type Pictures = std::collections::BTreeMap<String, String>;`, mapping a monitor device name such as `\\.\DISPLAY1` to a picture path.
  - `pub fn parse(text: &str) -> Pictures`: invalid JSON, more than 64 entries, or a path longer than 32768 characters gives an empty map.

- [ ] **Step 1: Write the failing tests.** In `wallpaper.rs`:

```rust
#[test]
fn the_style_comes_from_the_registry_pair() {
    assert_eq!(style("10", "0"), Style::Fill);
    assert_eq!(style("6", "0"), Style::Fit);
    assert_eq!(style("2", "0"), Style::Stretch);
    assert_eq!(style("0", "0"), Style::Center);
    assert_eq!(style("22", "0"), Style::Span);
    assert_eq!(style("0", "1"), Style::Tile);
    assert_eq!(style("", ""), Style::Fill);
}

#[test]
fn each_style_places_the_picture() {
    let m = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    let screen = Rect { left: 0, top: 0, right: 3840, bottom: 1080 };
    assert_eq!(placements(Style::Stretch, (100, 100), m, screen), vec![m]);
    assert_eq!(placements(Style::Center, (100, 50), m, screen), vec![Rect { left: 910, top: 515, right: 1010, bottom: 565 }]);
    assert_eq!(placements(Style::Fit, (1000, 1000), m, screen), vec![Rect { left: 420, top: 0, right: 1500, bottom: 1080 }]);
    assert_eq!(placements(Style::Tile, (32, 32), m, screen), vec![m]);
    assert_eq!(placements(Style::Span, (3840, 1080), m, screen), vec![screen]);
}
```

  In `shell_wallpaper.rs`:

```rust
#[test]
fn the_picture_map_is_read_safely() {
    let map = parse(r#"{"\\\\.\\DISPLAY1":"C:\\a.jpg"}"#);
    assert_eq!(map.get(r"\\.\DISPLAY1").map(String::as_str), Some(r"C:\a.jpg"));
    assert!(parse("not json").is_empty());
    let many: Pictures = (0..65).map(|i| (format!("D{i}"), "p".to_string())).collect();
    assert!(parse(&serde_json::to_string(&many).unwrap()).is_empty());
}
```

- [ ] **Step 2: Run them.** `cargo test wallpaper` should FAIL to compile, because the modules don't exist yet.
- [ ] **Step 3: Implement the pure parts.** `contain` is like `cover`, but it scales by the smaller ratio.
- [ ] **Step 4: Implement the host drawing.**
  - Read `WallpaperStyle` and `TileWallpaper` from `HKCU\Control Panel\Desktop`, and `wallpapers.json` once per repaint.
  - For each `(device, rect)` from `monitor_devices()`, use the map's picture for that device if it has one, otherwise the `SPI_GETDESKWALLPAPER` picture. Draw it with `placements`.
  - For `Tile`, fill with a GDI+ texture brush. Declare `GdipCreateTexture`, `GdipFillRectangleI` and `GdipDeleteBrush` beside the existing externs.
  - The `COLOR_BACKGROUND` fill already shows around Center and Fit.
  - Register `CHANGED` in `desktop::create`, allow it through `ChangeWindowMessageFilterEx`, and repaint when it arrives.
- [ ] **Step 5: Implement the overlay side (shell mode only).**
  - In `appearance_effects.rs`, a shell-mode branch replaces the two `native_status` calls:
    - The monitors are the `GetMonitorInfoW` device names, sorted left to right and then top to bottom. Each one's "current" picture is its map entry, or the `SPI_GETDESKWALLPAPER` path.
    - Setting a monitor's picture writes the map with `write_json_atomic` and posts `CHANGED` to `GetShellWindow()`.
  - `set_wallpaper` in shell mode also deletes `wallpapers.json` and posts `CHANGED`, so a theme's all-monitor wallpaper shows everywhere.
  - The restore journal (`wallpaper-monitors-restore.json`) works unchanged.
- [ ] **Step 6: Run the tests again.** The same command should PASS, plus the full `cargo test` and clippy.
- [ ] **Step 7: Check in the VM, under the host.**
  - Set `WallpaperStyle` to 6 (Fit) with a portrait stock picture, then send `WM_SETTINGCHANGE`. Expected: the picture is fitted with bars. Screenshot: `b3-wallpaper-fit.png`.
  - Set Tile with a small picture. Screenshot: `b3-wallpaper-tile.png`.
  - Choose a per-monitor picture for monitor 1 in the overlay's wallpaper settings. Expected: it shows, and `wallpapers.json` holds it. Screenshot: `b3-wallpaper-monitor.png`.
  - Apply a theme. Expected: the map is gone and the theme's background shows.
- [ ] **Step 8: Commit.** `git commit -m "Shell mode: honour WallpaperStyle; per-monitor wallpapers through the host"`

### Task 6: Install a font (item 10)

**Files:**
- Modify: `src/font_install.rs` (`value_name`, `picked_files`, `install_user_fonts`)
- Modify: `src/commands.rs`, `src/command_run.rs`, `config/examples/menu.json` (the Install submenu's Font row)

**Interfaces:**
- Produces:
  - `pub fn value_name(file: &str) -> Option<String>`
  - `pub fn picked_files(buffer: &[u16]) -> Vec<String>`
  - `#[cfg(windows)] pub fn install_user_fonts(files: &[String]) -> (Vec<String>, Vec<String>)`: the installed names, and the skipped ones as `"name: reason"`.
  - Builtin command `install-font`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn the_registry_name_says_the_font_kind() {
    assert_eq!(value_name(r"C:\d\Inter-Regular.ttf").as_deref(), Some("Inter-Regular (TrueType)"));
    assert_eq!(value_name(r"C:\d\Font.TTC").as_deref(), Some("Font (TrueType)"));
    assert_eq!(value_name(r"C:\d\Font.otf").as_deref(), Some("Font (OpenType)"));
    assert_eq!(value_name(r"C:\d\readme.txt"), None);
}

#[test]
fn a_multi_select_lists_the_folder_then_the_names() {
    let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(picked_files(&w("C:\\d\0a.ttf\0b.otf\0\0")), [r"C:\d\a.ttf", r"C:\d\b.otf"]);
    assert_eq!(picked_files(&w("C:\\d\\a.ttf\0\0")), [r"C:\d\a.ttf"]);
    assert!(picked_files(&w("\0")).is_empty());
}
```

- [ ] **Step 2: Run them.** `cargo test --bin OmarchyOverlay -- the_registry_name a_multi_select` should FAIL, because the functions don't exist yet.
- [ ] **Step 3: Implement the pure functions.**
  - Split file names on `\` and `/` by hand.
  - `picked_files` joins the folder and each name with `\`.
- [ ] **Step 4: Implement `install_user_fonts`.**
  - For each file:
    - skip it when `value_name` is `None`;
    - skip it when a file of that name already exists in `folder()` (it may be loaded and cannot be overwritten);
    - otherwise copy it into `folder()`, set the HKCU Fonts value to the full copied path (reuse `open()`), and call `AddFontResourceW`.
  - Call `announce()` once at the end.
  - These fonts are the user's own, so don't add them to the journal of bundled fonts.
- [ ] **Step 5: Add the `install-font` builtin.**
  - **In shell mode:** open `GetOpenFileNameW`, following the call in `applications_ui.rs:16`, with:
    - flags `OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST`;
    - filter "Fonts (*.ttf;*.otf;*.ttc)";
    - a buffer of 32768 `u16`.
    Install the picked files and show "Installed: A, B. Skipped: c.ttf (already installed)." Cancel does nothing.
  - **Otherwise:** do exactly what `settings fonts` does today.
  - Change the Install › Font row's command to `install-font`.
- [ ] **Step 6: Run the tests again.** The same command should PASS, plus the full `cargo test` and clippy.
- [ ] **Step 7: Check in the VM, under the host.**
  - Install a stock open-licence font from the overlay's bundled `fonts` folder copied to Downloads, renamed so it isn't already installed.
  - Expected: Windows Terminal lists the font without a sign-out. Screenshot: `b3-font-installed.png`.
- [ ] **Step 8: Commit.** `git commit -m "Shell mode: Install › Font copies and registers fonts for the user"`

### Task 7: Explorer on demand, overlay side (item 13, part 1)

**Files:**
- Create: `src/shell_request.rs` (shared, pure). Include it in both programs, as in Task 5.
- Modify: `src/windows.rs` (`shell_in`, near line 812)
- Modify: `Cargo.toml` (add the `windows-sys` feature `Win32_Storage_Packaging_Appx`)

**Interfaces:**
- Produces, in `shell_request.rs`:
  - `pub const OPEN_WITH_EXPLORER: usize = 0x4F4D_4531;`, the `dwData` value sent to `Shell_TrayWnd`.
  - `pub const MAX: usize = 2048;`
  - `pub fn explorer_target(path: &str, args: &str) -> Option<String>`:
    - Returns the path itself for an `ms-settings:` path (case-insensitive).
    - Returns `shell:AppsFolder\<AUMID>`, unquoted, when the path's file name is `explorer.exe` and the args are that target in quotes with a `!` in the AUMID. The `!` marks a packaged app.
    - Returns `None` for anything else.
  - `pub fn encode(target: &str) -> Vec<u8>` (UTF-8) and `pub fn decode(bytes: &[u8]) -> Option<String>`. `decode` accepts only UTF-8 of at most `MAX` bytes, starting `ms-settings:` or `shell:AppsFolder\`, with no `"` and no control characters.
  - `pub fn desktop_app(manifest: &str, app_id: &str) -> bool`: true when the `<Application Id="app_id" …>` element has `EntryPoint="Windows.FullTrustApplication"` or `RuntimeBehavior="packagedClassicApp"` or `"win32App"`, with any namespace prefix.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn settings_pages_and_packaged_apps_need_explorer() {
    assert_eq!(explorer_target("ms-settings:display", "").as_deref(), Some("ms-settings:display"));
    assert_eq!(explorer_target("MS-SETTINGS:", "").as_deref(), Some("MS-SETTINGS:"));
    let calc = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
    assert_eq!(explorer_target("explorer.exe", &format!("\"{calc}\"")).as_deref(), Some(calc));
    assert_eq!(explorer_target("explorer.exe", r#""shell:AppsFolder\Microsoft.Windows.Explorer""#), None);
    assert_eq!(explorer_target(r"C:\Windows\notepad.exe", ""), None);
    assert_eq!(explorer_target("explorer.exe", r"C:\"), None);
}

#[test]
fn the_host_takes_only_known_targets() {
    assert_eq!(decode(&encode("ms-settings:display")).as_deref(), Some("ms-settings:display"));
    assert_eq!(decode(b"cmd.exe /c calc"), None);
    assert_eq!(decode(format!("ms-settings:{}", "a".repeat(3000)).as_bytes()), None);
    assert_eq!(decode(b"ms-settings:a\"b"), None);
    assert_eq!(decode(b"ms-settings:a\nb"), None);
}

#[test]
fn a_full_trust_app_opens_without_explorer() {
    let manifest = r#"<Applications><Application Id="App" Executable="wt.exe" EntryPoint="Windows.FullTrustApplication"/><Application Id="Other" Executable="x.exe" EntryPoint="X.App"/></Applications>"#;
    assert!(desktop_app(manifest, "App"));
    assert!(!desktop_app(manifest, "Other"));
    assert!(!desktop_app(manifest, "Missing"));
    assert!(desktop_app(r#"<Application Id="A" uap10:RuntimeBehavior="packagedClassicApp"/>"#, "A"));
}
```

- [ ] **Step 2: Run them.** `cargo test shell_request` should FAIL to compile, because the module doesn't exist yet.
- [ ] **Step 3: Implement the pure functions.** `desktop_app` scans for `<Application` or `<…:Application` tags with string searches; there is no XML crate.
- [ ] **Step 4: Gate `shell_in`.** Only when `binds::shell_mode()` is on and `explorer_target(path, args)` is `Some(target)`:
  1. For a `shell:AppsFolder\` target, launch directly when the app is a packaged desktop app. That means `GetPackagesByPackageFamily` on the part before `!`, then `GetPackagePathByFullName` on the first full name, then reading `AppxManifest.xml`, then `desktop_app` with the part after `!`. Any failure counts as "needs Explorer".
  2. Find `Shell_TrayWnd`. If its process is not the host (reuse the `shell_tray::from_host` check), launch directly: Explorer is the shell right now.
  3. Send `WM_COPYDATA` with `OPEN_WITH_EXPLORER` and `encode(target)` through `SendMessageTimeoutW` (`SMTO_ABORTIFHUNG`, 2000 ms). A result of 1 means the host took it: return success. Anything else: log it and launch directly as before.
- [ ] **Step 5: Run the tests again.** The same command should PASS, plus the full `cargo test` and clippy.
- [ ] **Step 6: Commit.** `git commit -m "Shell mode: send Settings and Store app launches to the host"`

### Task 8: Explorer on demand, host side (item 13, part 2)

**Files:**
- Create: `src/shell_host/explorer_visit.rs` (a pure state machine with tests, and the Windows glue)
- Modify: `src/shell_host/main.rs` (declare the modules `explorer_visit` and the shared `shell_request`)
- Modify: `src/shell_host/tray.rs` (a `WM_COPYDATA` arm; `create` tolerates an already-registered class; `close` clears `ICONS`)
- Modify: `src/shell_host/desktop.rs` (`create` tolerates an already-registered class)
- Modify: `src/shell_host/appbar.rs` (`pub fn forget_all()` clears `BARS` and `AUTO_HIDE`)

**Interfaces:**
- Consumes: `shell_request::{OPEN_WITH_EXPLORER, decode}` from Task 7.
- Produces, in `explorer_visit.rs` (`Step` and `Order` derive `Debug, Clone, Copy, PartialEq`):
  - `pub enum Step { Idle, Closing { since: u64 }, Starting { since: u64 }, Opening { since: u64 }, Settling { since: u64 }, Ending { since: u64 }, Handing { since: u64 } }`
  - `pub enum Order { None, StartExplorer, Open, AskToExit, Kill, Exit, Reclaim }`
  - `#[derive(Default)] pub struct Seen { pub ours_gone: bool, pub explorer_shell: bool, pub app_up: bool, pub explorer_gone: bool, pub other_host: bool }`
  - `pub fn begin(step: Step, now: u64) -> Option<Step>`: `Some(Closing { since: now })` only from `Idle`.
  - `pub fn tick(step: Step, now: u64, seen: &Seen) -> (Step, Order)`, with time limits in ms: `CLOSE` 2_000, `START` 10_000, `OPEN` 15_000, `SETTLE` 1_000, `END` 5_000, `HAND` 5_000.
    - **Closing:** when `ours_gone` or `CLOSE` has passed, go to Starting and order StartExplorer.
    - **Starting:** when `explorer_shell`, go to Opening and order Open. After `START`, go to Ending and order AskToExit.
    - **Opening:** when `app_up`, go to Settling with no order. After `OPEN`, go to Ending and order AskToExit.
    - **Settling:** after `SETTLE`, go to Ending and order AskToExit.
    - **Ending:** when `explorer_gone`, go to Handing with no order. After `END`, go to `Ending { since: now }` and order Kill.
    - **Handing:** when `other_host`, go to Idle and order Exit. After `HAND`, go to Idle and order Reclaim.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn a_visit_opens_the_target_then_hands_the_shell_back() {
    let s = begin(Step::Idle, 0).unwrap();
    let (s, o) = tick(s, 300, &Seen { ours_gone: true, ..Seen::default() });
    assert_eq!((s, o), (Step::Starting { since: 300 }, Order::StartExplorer));
    let (s, o) = tick(s, 900, &Seen { explorer_shell: true, ..Seen::default() });
    assert_eq!((s, o), (Step::Opening { since: 900 }, Order::Open));
    let (s, o) = tick(s, 1500, &Seen { app_up: true, ..Seen::default() });
    assert_eq!((s, o), (Step::Settling { since: 1500 }, Order::None));
    let (s, o) = tick(s, 2500, &Seen::default());
    assert_eq!((s, o), (Step::Ending { since: 2500 }, Order::AskToExit));
    let (s, o) = tick(s, 3000, &Seen { explorer_gone: true, ..Seen::default() });
    assert_eq!((s, o), (Step::Handing { since: 3000 }, Order::None));
    assert_eq!(tick(s, 4000, &Seen { other_host: true, ..Seen::default() }), (Step::Idle, Order::Exit));
}

#[test]
fn a_stuck_explorer_is_ended_and_the_shell_taken_back() {
    assert_eq!(tick(Step::Starting { since: 0 }, 10_000, &Seen::default()), (Step::Ending { since: 10_000 }, Order::AskToExit));
    assert_eq!(tick(Step::Opening { since: 0 }, 15_000, &Seen::default()), (Step::Ending { since: 15_000 }, Order::AskToExit));
    assert_eq!(tick(Step::Ending { since: 0 }, 5_000, &Seen::default()), (Step::Ending { since: 5_000 }, Order::Kill));
    assert_eq!(tick(Step::Handing { since: 0 }, 5_000, &Seen::default()), (Step::Idle, Order::Reclaim));
}

#[test]
fn a_second_request_during_a_visit_is_refused() {
    assert!(begin(Step::Opening { since: 0 }, 5).is_none());
    assert_eq!(begin(Step::Idle, 5), Some(Step::Closing { since: 5 }));
}
```

- [ ] **Step 2: Run them.** `cargo test --bin OmarchyShell -- a_visit a_stuck a_second` should FAIL, because the module doesn't exist yet.
- [ ] **Step 3: Implement `begin` and `tick`.**
- [ ] **Step 4: Implement the Windows glue in `explorer_visit.rs`.** All of it runs on the host's main thread.
  - **`pub fn request(data: &[u8]) -> LRESULT`**, called by the tray's `WM_COPYDATA` arm for `OPEN_WITH_EXPLORER`:
    - If `decode` fails, log it and return 0.
    - If `begin` refuses, log "visit already running; dropped" and return 0.
    - Otherwise store the target and step, start a thread timer (`SetTimer(null, 0, 100, Some(timer_proc))`), and return 1.
    - The windows close on the first tick, not inside the message, so the overlay's `SendMessageTimeoutW` returns first.
  - **Closing** (first tick): `desktop::close()`, `tray::close()`, `appbar::forget_all()`. `ours_gone` means `GetShellWindow()` is null and `FindWindowW("Shell_TrayWnd")` is null.
  - **StartExplorer:** spawn `%WINDIR%\explorer.exe`.
    - `explorer_shell` means `GetShellWindow()` is owned by a process whose image name is `explorer.exe`. Record that pid then.
    - Ending kills only that pid. A File Explorer window in another process is left alone.
  - **Open:** `ShellExecuteW(null, null, target, …, SW_SHOWNORMAL)`.
    - `app_up` means the foreground window's class is `ApplicationFrameWindow` or `Windows.UI.Core.CoreWindow`.
  - **AskToExit:** post `0x5B4` (Explorer's own "exit" message) to the `Shell_TrayWnd` owned by the recorded pid.
    - `explorer_gone` means the recorded process has exited, or no pid was ever recorded and no `Shell_TrayWnd` exists.
  - **Kill:** `TerminateProcess` on the recorded pid only.
  - **Handing:**
    - `other_host` means a `Shell_TrayWnd` exists whose process is `OmarchyShell.exe` with a pid other than ours. Windows starts the registered shell again when the shell window's owner exits (B1, P13). That new host adopts the running overlay and skips startup apps, because the session markers are already set.
    - **Exit:** log "visit done; the new host takes over", then `std::process::exit(0)`.
    - **Reclaim:** `desktop::create()` and `tray::create()` again. `tray::create` broadcasts `TaskbarCreated`, so apps re-add their icons and the overlay's bar re-registers.
  - Log every step change with its elapsed ms, and kill the timer at Idle.
  - In `tray::create` and `desktop::create`, a `RegisterClassW` failure with `ERROR_CLASS_ALREADY_EXISTS` is fine. `tray::close` clears `ICONS`.
- [ ] **Step 5: Run the tests again.** The same command should PASS, plus the full `cargo test`, clippy and both release builds.
- [ ] **Step 6: Check in the VM, under the host.** Record a video, starting after the desktop is up.
  - **Settings:** open menu › Settings (`ms-settings:`), and `ms-settings:display` from the bar. Expected:
    - Settings opens. Explorer's taskbar shows for a few seconds and goes.
    - The bar, wallpaper and tray icons come back, and Settings stays usable.
    - `shell.log` shows each step and "the new host takes over".
    - Only one `OmarchyShell` remains (`Get-Process`).
  - **Store app:** open Calculator from the app list. Expected: the same.
  - **Packaged desktop app:** open Windows Terminal from the app list. Expected: it opens directly, with no visit and no taskbar flash.
  - **Review Focus 3:** open File Explorer with Super+E, then open Settings. Expected: the File Explorer window survives.
  - **Review Focus 4:** count startup app processes before and after two visits. Expected: the same count. Tray icons return within about 2 s.
  - **Review Focus 2:** open Settings while a test hook delays Explorer, or by killing Explorer by hand during Opening. Expected: within about 25 s the host is back with one copy running.
  - Screenshots: `b3-settings-opened.png`, `b3-calculator-opened.png`, `b3-after-visit-bar-back.png`.
  - Video: `~/Videos/omarchy-overlay/shell-evidence/b3-explorer-on-demand.mp4`.
  - Measure: the taskbar is visible for N seconds, and Settings takes N seconds to open. Record both in findings.
- [ ] **Step 7: Commit.** `git commit -m "Shell host: borrow Explorer to open Settings and Store apps, then hand the shell back"`

### Task 9: Whole-session check, docs and hand-off

- [ ] **Step 1: Build and copy.** Release-build both programs and build the zips with `package.py`. Install them in the VM with `INSTALL.cmd --shell`. Run the full `cargo test` and clippy one last time.
- [ ] **Step 2: Record one whole-session video** (`~/Videos/omarchy-overlay/shell-evidence/b3-shell-mode-tour.mp4`), starting after the desktop is up. It shows:
  - turning shell mode on from the menu and signing out;
  - Settings and Calculator opening;
  - the full-screen form;
  - a font install;
  - a per-monitor wallpaper;
  - turning shell mode off.

  Blur and caption it as in the B1 tour.
- [ ] **Step 3: Update `docs/shell/findings.md`.**
  - Mark work-list items 2, 7, 9, 10 and 13 "Done in B3".
  - Add a section "## B3 checks in the VM" with a line per Review Focus item and the evidence names.
  - Update the Recommendation: if Settings and Store apps now open, shell mode loses nothing on the must-have list. Say so, with the measured taskbar flash.
  - Note what is still open (see "Not in this plan").
- [ ] **Step 4: README section "Shell mode (experimental)".**
  - Cover: what it replaces; turning it on and off (menu, `INSTALL.cmd --shell`); the Settings and Store visit; and recovery from a black screen (Ctrl+Alt+Del, Task Manager, Run `explorer.exe`, then RECOVER.cmd).
  - No screenshots from Matt's session. Use only the VM's `b3-*` images, with a stock theme.
- [ ] **Step 5: Clean up.**
  - Run `shell_vm.py clear`, check that status is `explorer`, and shut "Windows 11" down. Don't touch "Windows 11 Test".
  - Refresh the backup bundle in `~/Backups/omarchy-overlay/` and on the "Coding Work" USB drive, as in the merge-plan memory.
- [ ] **Step 6: Commit.** `git commit -m "Record the B3 checks in the shell findings; README shell mode section"`

## Not in this plan

- **`ABM_SETSTATE` and `ABM_GETTASKBARPOS`.** There is no taskbar to describe. B2 already stopped the overlay depending on them.
- **Hiding Explorer's taskbar during a visit.** It shows for a few seconds. Revisit only if Task 8's measurement is long or Matt finds it jarring.
- **Clearing the value for every account on uninstall.** Only accounts that are signed in, and only if the Task 2 probe shows a black screen.
- **A real second monitor and an administrator account:** item 11, Matt's hardware day.
- **Toast actions, `Shell_NotifyIconGetRect`, Win+D and Win+X:** as listed in B2.
