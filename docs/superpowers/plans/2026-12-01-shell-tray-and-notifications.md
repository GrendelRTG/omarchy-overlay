# Shell Tray, Notifications and B1 Bugs (Phase B, plan 2 of 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In shell mode, the overlay's bar shows every app's tray icons and passes clicks through to them. The overlay shows toasts and tray balloons as its own notification card. The bar's status area reaches Quick Settings and the notification list. The four bugs the B1 VM tests found are fixed.

**Architecture:**
- The host keeps the tray icon list it already collects. It sends the visible icons to the overlay's main window as JSON in `WM_COPYDATA`, each time the list changes and whenever the overlay asks.
- The overlay draws those icons in its bar and posts clicks straight to each app's callback window. The message format and the click messages live in one pure file, `src/tray_list.rs`, which both programs compile.
- Notifications come from `UserNotificationListener`, polled once a second on a background thread, because its change event fails without package identity (P7). They are drawn in a new card window.
- All of this is gated on shell mode (`binds::shell_mode()`), so normal mode keeps Explorer's tray popup and Windows' own toasts.

**Tech Stack:**
- Rust 1.99.1.
- `windows-sys` for Win32.
- The `windows` crate for WinRT (`UI::Notifications::Management`).
- `serde_json`.
- The libvirt VM "Windows 11", driven through `scripts/vm.py` and `scripts/shell_vm.py`.

**Spec:**
- `docs/superpowers/specs/2026-11-30-explorer-free-shell-design.md` (the Phase B outline).
- `docs/shell/findings.md`: P2, P6, P7 and P8, and Phase B work-list items 3, 4, 6 (Quick Settings part), 14, 15, 16 and 17.

**Other plans:**
- **B1 (done):** volume keys, Super+E (File Explorer as the file manager, P9), Super+R, the watchdog and startup apps.
- **B3:** shell mode on and off, install and uninstall, Explorer on demand for Settings, app-bar extras, wallpaper and fonts (items 2, 7, 9, 10, 13).
- **Item 11:** a hardware test day for Matt.

**Matt's must-haves, and where each one is covered:**
- **Notifications:** Tasks 5 and 6.
- **Volume:** done in B1. The OSD stays as it is.
- **Keybinds:** done in B1. Task 7 adds Super+N.
- **A file manager:** done in B1 (P9, Super+E).
- **Today's bugs:** Tasks 1 and 2.

## Global Constraints

- **Branch and worktree:** branch `explorer-free-shell`, worktree `/home/matt/Projects/omarchy-overlay-explorer-free`. Don't push or merge until Matt asks.
- **Checks:**
  - `RUSTUP_TOOLCHAIN=1.99.1 cargo test`. Today it passes 182 + 23. Counts only grow.
  - `RUSTUP_TOOLCHAIN=1.99.1 cargo clippy --target x86_64-pc-windows-msvc --bins -- -D warnings`.
  - Release builds of both programs: `cargo xwin build --release --target x86_64-pc-windows-msvc`.
- **Normal mode is unchanged.** Under Explorer, the overlay behaves exactly as before. Every new behaviour is gated on `binds::shell_mode()`, which is true only with `OMARCHY_OVERLAY_SHELL=1`, and only the host sets that.
- **VM rules:**
  - Work only in the VM **"Windows 11"**, as the worktest account.
  - Never touch "Windows 11 Test" (Orbit's VM), Matt's laptop, the author's own account, or the HKLM shell value.
  - Check ListAgents before starting the VM.
  - When done, run `shell_vm.py clear` and shut the VM down.
  - Never save or record the sign-in screen: the account picture is a personal photo.
- **Evidence:**
  - Screenshots and videos go in `docs/shell/evidence/`, named `b2-*`.
  - Blur private items: File Explorer's folder pins and names, and the app grid's dev entries.
  - Use a stock theme and background.
- **AGENTS.md:** no names, paths or settings from the author's private build.
- **Commits** end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Python** runs as `uv run python`.

## Review Focus

1. **An app quits without removing its icon** (crash, or killed in Task Manager). Expected: the icon leaves the bar within about 2 s. A ghost icon that does nothing when clicked is not acceptable. (Task 3 `drop_dead` test, plus a VM step.)
2. **More tray icons than fit**, for example 15. Expected: Sound, Network and Power stay on the bar. The extra icons sit behind a `+N` item that opens a menu. (Task 4 `inline_count` test.)
3. **The overlay restarts while the host keeps running** (menu Restart, or a crash). Expected: the new copy asks the host for the list, and the icons come back without any app adding them again. (Task 3 request message, plus a Task 4 VM step.)
4. **An app posts many toasts at once**, for example ten. Expected: the card shows the newest three and a "+7 more" line, not ten stacked cards. The toasts already in the history when the overlay starts are never shown as new. (Task 5 `fresh` and `card_rows` tests.)
5. **A tray icon whose app runs as administrator.** The overlay runs unelevated, so UIPI blocks the posted click. Expected: nothing breaks. The overlay logs "click blocked" once per icon, and the icon stays in the bar. (Task 4 VM step.)

---

### Task 1: Host keeps its tray window and accepts repeated adds (items 15, 16)

**Files:**
- Modify: `src/shell_host/tray.rs` (`window_proc`, `close`)
- Modify: `src/shell_host/tray_message.rs` (`apply`, its test)

**Interfaces:**
- Produces:
  - `apply(icons, TrayCommand::Add, icon)` for an icon that is already known updates it, like Modify, and returns `true`.
  - `tray::close()` posts `WM_CLOSE` with `wparam == CLOSE_FROM_HOST`.

- [ ] **Step 1: Write the failing test.** In `tray_message.rs`, rename `apply_keeps_the_icon_list` to `apply_treats_a_repeated_add_as_a_change` and change its second assertion:

```rust
let (_, again) = parse(&message(0, 5, 1, NIF_TIP, "Again")).unwrap();
assert!(apply(&mut icons, TrayCommand::Add, again), "a repeated add after a host restart succeeds");
assert_eq!((icons.len(), icons[0].tip.as_str()), (1, "Again"));
```

- [ ] **Step 2: Run it.** `RUSTUP_TOOLCHAIN=1.99.1 cargo test --bin OmarchyShell apply_treats` should FAIL: "a repeated add after a host restart succeeds".
- [ ] **Step 3: Implement.** In `apply`, the pair `(TrayCommand::Add, Some(at))` takes the Modify branch. Share one helper, `fn change(known: &mut TrayIcon, icon: TrayIcon)`, between Add and Modify. Update the doc comment: Explorer refuses a repeated add, but the host accepts it so apps stop retrying.
- [ ] **Step 4: Run it again.** The same command should PASS.
- [ ] **Step 5: Stop outside closes of the tray window (item 15).** Copy the guard from `desktop.rs` (`WM_CLOSE if wparam != CLOSE_FROM_HOST => 0`) into `tray.rs`:
  - Add a `CLOSE_FROM_HOST` constant.
  - `close()` posts it.
  - `window_proc` logs `"tray: WM_CLOSE from outside ignored"` and returns 0.

  The B1 test showed Restart Manager destroys the window after the close query. With no `WM_CLOSE` handler, `DefWindowProc` calls `DestroyWindow`.
- [ ] **Step 6: Check in the VM.**
  - Host as the shell: `shell_vm.py set …`, then `signin`.
  - Run the RmShutdown repro from the B1 check: register the overlay's exe with Restart Manager and call `RmShutdown`.
  - Expected: `FindWindow("Shell_TrayWnd")` still returns the host's window afterwards. `shell.log` shows the ignore line and `(Crashed): StartOverlay`.
  - Then kill the host. In `shell.log`, the new host's tray lines show `-> ok` for the overlay's re-add, with no run of `refused`.
  - Screenshot: `b2-fix-tray-window-kept.png`.
- [ ] **Step 7: Commit.** `git commit -m "Shell host: keep the tray window on outside closes, accept repeated icon adds"`

### Task 2: Overlay starts and restarts cleanly in shell mode (items 14, 17)

**Files:**
- Modify: `src/bar.rs` (`recover_taskbar`, `start`, `apply_taskbar`, `restore_taskbar`)
- Modify: `src/windows.rs` (the exit path at `app.restore()` near line 1776)
- Modify: the start-up recovery in `src/recovery.rs` (the place that restores placements from the positions record)

**Interfaces:**
- Produces (pure, in `bar.rs` or `bar_model.rs`): `pub fn taskbar_recovery(shell_mode: bool) -> bool`, which is false in shell mode.
- Produces (pure): `pub fn keep_placements(shell_mode: bool, exit_reason: u8) -> bool`, true for `(true, 4)` only. Exit reason 4 is Restart.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test]
fn shell_mode_leaves_the_taskbar_record_alone() {
    assert!(!taskbar_recovery(true));
    assert!(taskbar_recovery(false));
}
#[test]
fn only_a_shell_mode_restart_keeps_placements() {
    assert!(keep_placements(true, 4));
    assert!(!keep_placements(false, 4));
    assert!(!keep_placements(true, 0));
}
```

- [ ] **Step 2: Run them.** `cargo test shell_mode_leaves only_a_shell_mode` should FAIL, because the functions don't exist yet.
- [ ] **Step 3: Implement item 14.**
  - When `taskbar_recovery` is false, `recover_taskbar` returns `Ok(false)` without reading or deleting `taskbar-restore.json`. The record belongs to Explorer's taskbar. Keep it so the next Explorer session restores auto-hide.
  - In shell mode the bar never hides or restores a taskbar. `apply_taskbar` and `restore_taskbar` return at once, so no record is written against the host's appbar window.
  - This fixes the root cause: the host's `ABM_GETSTATE` never reports auto-hide, so recovery could never succeed. The host needs no change.
- [ ] **Step 4: Implement item 17 (window placements only).**
  - Read how `save_positions` writes the placement record and how start-up recovery restores it.
  - When `keep_placements` is true:
    - The exiting copy skips `self.saved.restore` but still saves the record.
    - The new copy, started with `--restart`, loads that record into `saved` as its originals and does not move the windows.
  - The originals the user had before tiling then survive any number of Restarts, and the final Exit puts them back.
  - Leave the theme restore (`appearance_effects::restore`) as it is. Skipping it would let the new copy record the dark theme as the "original". Ledger that as a ruling.
- [ ] **Step 5: Run them again.** The same command should PASS. Then run the full `cargo test`.
- [ ] **Step 6: Check in the VM.**
  - **Item 14:** write `1` to `taskbar-restore.json` and sign in with the host as the shell. Expected: the bar is up and there is no "Recovery needs attention" box. Then switch to the Explorer shell. Expected: the taskbar becomes auto-hide again and the record is gone. Screenshot: `b2-fix-recovery-no-box.png`.
  - **Item 17:** with two tiled windows, record a menu Restart (`b2-after-restart-no-flicker.mp4`). Expected: the windows don't jump back to their old places. A short theme flash may remain (ruling above).
  - Finally, use the menu's Exit under Explorer. Expected: the windows return to their places from before tiling.
- [ ] **Step 7: Commit.** `git commit -m "Shell mode: leave Explorer's taskbar record alone, keep placements across Restart"`

### Task 3: Host sends the tray list to the overlay (item 3, host side)

**Files:**
- Create: `src/tray_list.rs` (pure, compiled by both programs)
- Modify: `src/main.rs` (`mod tray_list;`)
- Modify: `src/shell_host/main.rs` (`#[cfg(any(windows, test))] #[path = "../tray_list.rs"] mod tray_list;`)
- Modify: `src/shell_host/tray_message.rs` (parse `NIF_STATE` hidden; parse `NIF_INFO`, used in Task 6)
- Modify: `src/shell_host/tray.rs` (send timer, dead-icon sweep, request message; `click` uses `tray_list`)

**Interfaces:**
- Produces (`tray_list.rs`, no Windows imports):
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct TrayEntry { pub window: u32, pub id: u32, pub callback: u32, pub version: u32, pub icon: u32, pub tip: String }`
  - `pub const TRAY_LIST: usize = 0x4F4D_5431;`, the `dwData` of the list message ('OMT1'). Its payload is `serde_json` of `Vec<TrayEntry>`.
  - `pub const BALLOON: usize = 0x4F4D_4231;`, the `dwData` of a balloon ('OMB1'). Used in Task 6.
  - `pub const REQUEST: &str = "OmarchyOverlay.TrayList";`, a registered window message the overlay posts to `Shell_TrayWnd` to ask for the list.
  - `pub fn callback_params(version: u32, id: u32, message: u32, x: i32, y: i32) -> (usize, isize)`. Version ≥ 4 gives `(MAKELONG(x, y), MAKELONG(message, id))`. Older versions give `(id, message)`.
  - `pub fn click_messages(version: u32, right: bool) -> Vec<u32>`. Down and up, plus `NIN_SELECT` (`0x400`, left) or `WM_CONTEXTMENU` (`0x7B`, right) for version ≥ 4.
  - `pub fn inline_count(total: usize, max: usize) -> usize`. Used in Task 4.
- Produces (`tray_message.rs`): `TrayIcon` gains `pub hidden: bool` (`NIF_STATE` `0x08`, with `NIS_HIDDEN` `0x1` in both state and mask) and `pub info: Option<(String, String)>` (title and text when `NIF_INFO` `0x10` is set and the text is not empty).
  - Offsets: `dwState` is at `TIP + 256` and `dwStateMask` at `TIP + 260`. `szInfo` is at `TIP + 264` (256 UTF-16 units). `szInfoTitle` is at `VERSION + 4` (64 units).
- Produces (host): `pub fn drop_dead(icons: &mut Vec<TrayIcon>, alive: impl Fn(u32) -> bool) -> bool`, in `tray_message.rs`. It returns true when anything was removed.

- [ ] **Step 1: Write the failing tests.**
  - `tray_list.rs`:
    - `callback_params(4, 7, 0x201, 10, 20) == (pack(10, 20), pack(0x201, 7))`, and `callback_params(0, 7, 0x201, 10, 20) == (7, 0x201)`.
    - `click_messages(4, true) == [0x204, 0x205, 0x7B]` and `click_messages(3, false) == [0x201, 0x202]`.
    - A JSON round trip of a `TrayEntry` with a non-ASCII tip ("Lautstärke").
  - `tray_message.rs`:
    - `parses_the_hidden_state`: an Add with `NIF_STATE` and state and mask 1 gives `hidden == true`. A Modify with `NIF_STATE` and state 0, mask 1 gives `hidden == false` after `apply`.
    - `parses_a_balloon`: `NIF_INFO` with title "Backup" and text "Done" gives `info == Some(("Backup".into(), "Done".into()))`. The same message without `NIF_INFO` gives `None`.
    - `drop_dead_removes_icons_of_closed_windows`: icons for windows 1 and 2, with `alive = |w| w == 2`. Expect the result `true` and only window 2 left. A second call returns `false`.
- [ ] **Step 2: Run them.** `cargo test --bin OmarchyShell` and `cargo test --bin OmarchyOverlay tray_list` should FAIL to compile, because the items are missing.
- [ ] **Step 3: Implement `tray_list.rs` and the parser changes.** Rewrite the host's `click` (the `--click` CLI) on top of `callback_params` and `click_messages`. Its behaviour stays the same.
- [ ] **Step 4: Run them again.** The same commands should PASS.
- [ ] **Step 5: Implement sending in `tray.rs`.**
  - **On any change:** after a successful `apply` that changed the list, or a `drop_dead` that returned true, call `SetTimer(window, SEND, 150, None)`. This coalesces the burst of adds at sign-in.
  - **On `WM_TIMER` `SEND`:** kill the timer. Then `FindWindowW("OmarchyOverlay.Main")` and `SendMessageTimeoutW(WM_COPYDATA, SMTO_ABORTIFHUNG, 500 ms)` with `TRAY_LIST` and the non-hidden icons as `TrayEntry`. With no overlay window, send nothing.
  - **Dead-icon sweep:** in `create`, start `SetTimer(window, SWEEP, 2000, None)`. On each tick, run `drop_dead` with `IsWindow`.
  - **Requests:** register `REQUEST`. When it arrives, schedule `SEND`.
  - **Integrity:** `ChangeWindowMessageFilterEx(window, request, MSGFLT_ALLOW)`, so an elevated or lower-integrity overlay can ask.
  - Keep the per-icon log lines as they are.
- [ ] **Step 6: Run the checks.** `cargo test`, then clippy for both programs. Expected: green, with no warnings.
- [ ] **Step 7: Commit.** `git commit -m "Shell host: send visible tray icons to the overlay, drop icons of closed apps"`

### Task 4: Tray icons in the bar (item 3, overlay side)

**Files:**
- Create: `src/shell_tray.rs` (the overlay's copy of the list, the click and the overflow menu)
- Modify: `src/windows.rs` (main `proc`: `WM_COPYDATA` with `TRAY_LIST`; `ChangeWindowMessageFilterEx(main, WM_COPYDATA, MSGFLT_ALLOW)` in shell mode)
- Modify: `src/bar.rs` (`items`: the `SystemTray` module in shell mode; `paint`: draw entry icons; `WM_LBUTTONUP` and `WM_RBUTTONUP`; `poll_tray`: no `tray_popup::Client` in shell mode)
- Modify: `src/bar_model.rs` (`Module::SystemTray` description for shell mode)

**Interfaces:**
- Consumes: `tray_list::{TrayEntry, TRAY_LIST, REQUEST, callback_params, click_messages, inline_count}` (Task 3).
- Produces (`shell_tray.rs`):
  - `pub fn set(entries: Vec<TrayEntry>)`, called from `WM_COPYDATA`. It stores the list and asks the bar to rebuild.
  - `pub fn entries() -> Vec<TrayEntry>`.
  - `pub fn request()`, which posts `REQUEST` to `FindWindowW("Shell_TrayWnd")`. It is called at bar start and on `TaskbarCreated`.
  - `pub unsafe fn click(entry: &TrayEntry, right: bool)`, which calls `AllowSetForegroundWindow(owner pid)` and then posts each of `click_messages` with `callback_params` at the cursor. If a post fails with `ERROR_ACCESS_DENIED`, it logs `"tray: click blocked (app runs as administrator?)"` once per window.
  - `pub unsafe fn overflow_menu(owner: HWND, entries: &[TrayEntry], at: POINT)`. A `TrackPopupMenu` lists each tip's first line, and the chosen entry gets a left click.
- Bar actions: inline icon `i` uses action `20000 + i`, and the `+N` item uses `20999`. Both lie outside the task range `2000..=10000`.

- [ ] **Step 1: Write the failing test.** In `tray_list.rs`:

```rust
#[test]
fn inline_count_leaves_room_for_the_overflow_item() {
    assert_eq!(inline_count(5, 8), 5);
    assert_eq!(inline_count(8, 8), 8);
    assert_eq!(inline_count(15, 8), 7); // 7 icons + "+8"
    assert_eq!(inline_count(0, 8), 0);
}
```

- [ ] **Step 2: Run it.** `cargo test inline_count` should FAIL if Task 3 left the function as a stub.
- [ ] **Step 3: Implement `inline_count`, then the overlay side.**
  - **The tray module.** In shell mode, `Module::SystemTray` yields one `Item` per inline entry: an empty label, width 24, `icon: true`, and the tip as its tooltip. If `inline_count < total`, it adds a `+N` text item. With no entries it yields nothing. The cap is 8 icons. This keeps Sound, Network and Power on the bar, because `bar_model::arrange` drops everything after the first item that doesn't fit (Review Focus 2).
  - **Drawing.** `paint` draws each entry with `DrawIconEx` at the bar's icon size. Sign-extend the 32-bit handle: `entry.icon as i32 as isize as HICON`.
  - **Clicks.** A left click on `20000 + i` calls `shell_tray::click(entry, false)` and a right click calls it with `true`. A click on `20999` opens `overflow_menu`.
  - **No UIA lookup in shell mode.** `poll_tray` creates no `tray_popup::Client` in shell mode, which ends the repeated "Tray control lookup failed" log lines.
  - **Asking for the list.** Call `shell_tray::request()` at bar start and on `TaskbarCreated`.
- [ ] **Step 4: Run the checks.** `cargo test` and clippy should be green.
- [ ] **Step 5: Check in the VM, and record it.**
  - **Icons appear.** With the host as the shell, after sign-in the bar shows the startup apps' icons (Security, plus any installed tray app such as PowerToys or Everything if present). Screenshot: `b2-tray-icons.png`.
  - **Clicks.** A left click opens the app's window. A right click opens its menu, and the menu takes focus. Record both: `b2-tray-click.mp4`.
  - **Dead icons (Review Focus 1).** Kill a tray app with `Stop-Process -Force`. Expected: its icon is gone within about 2 s.
  - **Restart (Review Focus 3).** Use the menu Restart. Expected: the icons are back within 1 s and the apps re-add nothing (`shell.log` shows no new `Add` lines).
  - **Elevated app (Review Focus 5).** Start a tray app as administrator through the UAC prompt and click its icon. Expected: the "click blocked" log line appears and nothing crashes.
  - **Overflow (Review Focus 2).** Start enough tray instances to pass 8 icons, for example several copies of a small tray test app (`tests/windows-tray-prototype.ps1` may already add one). Expected: a `+N` item whose menu works.
- [ ] **Step 6: Commit.** `git commit -m "Shell mode: draw tray icons in the bar and pass clicks to their apps"`

### Task 5: Notification card from the listener (item 4)

**Files:**
- Modify: `Cargo.toml`. Add the `windows` features `"UI_Notifications"`, `"UI_Notifications_Management"`, `"ApplicationModel"` and `"Foundation_Collections"`.
- Create: `src/notifications.rs`. The pure diff and row logic, the polling thread, and finding the app's window.
- Create: `src/notification_card.rs`. The card window: create, paint, hit-test and hide.
- Modify: `src/main.rs` and `src/windows.rs`. Start the poller in shell mode, and drain its channel on the existing 1-second timer.

**Interfaces:**
- Produces (pure, `notifications.rs`):
  - `#[derive(Clone, Debug, PartialEq)] pub struct Toast { pub id: u32, pub app: String, pub aumid: String, pub title: String, pub body: String }`
  - `pub fn fresh(seen: &mut Option<HashSet<u32>>, current: &[u32]) -> Vec<u32>`
    - `None` (the first poll) seeds the set and returns nothing.
    - After that, it returns the IDs not seen before, in the order of `current`.
    - It forgets IDs no longer in `current`, so the set doesn't grow forever.
  - `pub fn card_rows(new: usize, max: usize) -> (usize, usize)` returns (rows shown, the "+N more" count).
  - `pub fn aumid_matches(aumid: &str, exe_stem: &str) -> bool` compares, ignoring case, the exe stem against the AUMID's last `.`, `!` or `\` segment, without `.exe`.
- Produces (thread): `pub fn start() -> (Receiver<Update>, Sender<Request>)`.
  - `enum Update { New(Vec<Toast>), All(Vec<Toast>), Denied }`
  - `enum Request { List, Remove(u32), ClearAll }`
  - The thread uses MTA COM and runs `UserNotificationListener::Current()`. If `GetAccessStatus()` is not `Allowed`, it calls `RequestAccessAsync()` once. If access is still denied, it sends `Denied` and stops polling.
  - Every second it calls `GetNotificationsAsync(NotificationKinds::Toast)?.get()` (the same blocking `.get()` that `lock_screen.rs` uses). It reads the texts from the `ToastGeneric` binding: the first text is the title, and the rest, joined with newlines, are the body.
- Produces (card, `notification_card.rs`):
  - `pub unsafe fn show_new(toasts: &[Toast], more: usize)` hides itself after 6 s.
  - `pub unsafe fn show_list(toasts: &[Toast])` stays open until Esc or a click elsewhere (`WM_ACTIVATE` inactive). The list ends with a "Clear all" row.
  - `pub unsafe fn show_denied()` shows one row: "Notification access is off for apps. Turn it on under Privacy → Notifications in Settings (needs Explorer)."
  - Each row has an `×` that sends `Remove(id)`. A click on a row's body focuses the app's window, found by matching window AUMID (`SHGetPropertyStoreForWindow`, `PKEY_AppUserModel_ID`) or `aumid_matches` against the owning process's exe stem, and hides the card. If no window matches, the click only hides the card.
  - **Placement and look:** the card sits at the top right of the primary monitor's work area, under the bar, 360 logical px wide. It is DPI-scaled, uses the bar's colours and font, is topmost, and is not activated for `show_new`.

- [ ] **Step 1: Write the failing tests** in `notifications.rs`:

```rust
#[test]
fn first_poll_shows_nothing_then_only_new_ids() {
    let mut seen = None;
    assert!(fresh(&mut seen, &[1, 2, 3]).is_empty());
    assert_eq!(fresh(&mut seen, &[1, 2, 3, 4]), vec![4]);
    assert!(fresh(&mut seen, &[1, 2, 3, 4]).is_empty());
}
#[test]
fn removed_ids_are_forgotten() {
    let mut seen = None;
    fresh(&mut seen, &[1, 2]);
    fresh(&mut seen, &[2]);
    assert_eq!(seen.as_ref().unwrap().len(), 1);
}
#[test]
fn a_burst_shows_three_rows_and_a_count() {
    assert_eq!(card_rows(1, 3), (1, 0));
    assert_eq!(card_rows(10, 3), (3, 7));
}
#[test]
fn aumid_matching() {
    assert!(aumid_matches("Microsoft.Windows.Notepad", "notepad"));
    assert!(aumid_matches(r"C:\Tools\backup.exe", "Backup"));
    assert!(!aumid_matches("Contoso.Mail", "notepad"));
}
```

- [ ] **Step 2: Run them.** `cargo test --bin OmarchyOverlay notifications` should FAIL, because the module is missing.
- [ ] **Step 3: Implement the pure functions.** Run the tests again. Expected: PASS.
- [ ] **Step 4: Implement the thread and the card.**
  - Start the poller only in shell mode.
  - On `Update::New`, call `show_new` with the newest `card_rows(n, 3).0` toasts.
  - Keep the latest `All` list for `show_list`. The thread sends `All` after every poll that changed anything.
- [ ] **Step 5: Run the checks.** `cargo test` and clippy for both programs should be green.
- [ ] **Step 6: Check in the VM, and record it.**
  - **One toast.** Post a WinRT toast from PowerShell as worktest, with the same snippet as P7. Expected: a card within about 1 s that hides itself after 6 s.
  - **A burst (Review Focus 4).** Post 10 toasts in a loop. Expected: three rows and "+7 more".
  - **Dismiss.** Click `×` on one row. Expected: it is gone from `GetNotificationsAsync`.
  - **Focus.** Click a Notepad toast, posted with Notepad's AUMID if that is practical, or else any toast. Expected: Notepad comes forward if it is open.
  - **Restart.** Use the menu Restart. Expected: the history is not shown again as new cards.
  - Video: `b2-notifications.mp4`. Screenshot: `b2-notification-card.png`.
- [ ] **Step 7: Commit.** `git commit -m "Shell mode: show toasts as an overlay notification card"`

### Task 6: Tray balloons in the card

Older apps send notifications as tray balloons (`NIF_INFO`), not toasts. Explorer turns them into toasts. Without Explorer they reach only the host.

**Files:**
- Modify: `src/shell_host/tray.rs` (forward balloons)
- Modify: `src/tray_list.rs` (`Balloon`)
- Modify: `src/notifications.rs` and `src/notification_card.rs` (rows that are not toasts)

**Interfaces:**
- Consumes: `TrayIcon.info` (Task 3), `BALLOON` (Task 3), and the card (Task 5).
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Balloon { pub entry: TrayEntry, pub title: String, pub text: String }` in `tray_list.rs`.
  - `pub const NIN_BALLOONUSERCLICK: u32 = 0x405;`
  - The card's row holds `enum Source { Toast(u32), Balloon(TrayEntry) }`. `Toast` gains `source: Source` in place of `id`.
  - Balloons are kept in memory only, up to the newest 20. They are not in Windows' history.

- [ ] **Step 1: Write the failing test.** In `tray_list.rs`, round-trip a `Balloon` through JSON. Also check that `callback_params(4, 7, NIN_BALLOONUSERCLICK, 0, 0).1 == pack(0x405, 7)`.
- [ ] **Step 2: Run it.** `cargo test balloon` should FAIL to compile.
- [ ] **Step 3: Implement.**
  - **Host.** After an Add or Modify whose `info` is `Some` and whose text is not empty, send `BALLOON` to the overlay window with `SendMessageTimeoutW`, as in Task 3.
  - **Overlay.** `WM_COPYDATA` `BALLOON` is a `show_new` with one row, titled with the icon's tip as the app name.
  - **Clicks.** Clicking the row posts `NIN_BALLOONUSERCLICK` to the icon's callback, using `callback_params`. `×` drops the balloon from the in-memory list.
- [ ] **Step 4: Run the checks.** `cargo test` and clippy should be green.
- [ ] **Step 5: Check in the VM.** Use a PowerShell `System.Windows.Forms.NotifyIcon` with `ShowBalloonTip(5000, "Backup", "Done", "Info")`. Expected: a card row that reads "Backup / Done", and clicking it raises the NotifyIcon's `BalloonTipClicked` event (the script writes a line). Screenshot: `b2-balloon.png`.
- [ ] **Step 6: Commit.** `git commit -m "Shell mode: show tray balloons in the notification card"`

### Task 7: Status area, notification list and Super+N (item 6, Quick Settings part)

**Files:**
- Modify: `src/desktops.rs` (`native_control`, `windows_panel`)
- Modify: `src/bar.rs` (actions 91 and 94 in `WM_LBUTTONUP`; tooltips in `items`)
- Modify: `src/binds.rs` (`SHELL_DEFAULT`)

**Interfaces:**
- Consumes: `notification_card::show_list` (Task 5).
- Produces (pure, `bar_model.rs`): `pub fn shell_action(action: usize) -> usize`. It maps 91 (Clock) to 209, 94 (Power) to 92 (Quick Settings) and 96 (Start) to 0 (the launcher), and passes everything else through. 209 is a new action meaning "open the notification list".
- In shell mode, `native_control(4)`, the `notifications` command, opens the overlay's list instead of sending Win+N. That covers the command, the Notifications module (action 200) and binds.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test]
fn shell_mode_routes_dead_windows_panels() {
    assert_eq!(shell_action(91), 209);
    assert_eq!(shell_action(94), 92);
    assert_eq!(shell_action(96), 0);
    assert_eq!(shell_action(92), 92);
}
```

  Extend `shell_defaults_fill_only_free_keys` in `binds.rs`: `with_shell_defaults(vec![])` contains `Super+N` bound to `notifications`.
- [ ] **Step 2: Run them.** `cargo test shell_mode_routes shell_defaults` should FAIL.
- [ ] **Step 3: Implement.**
  - The bar applies `shell_action` before its `match` when `binds::shell_mode()`.
  - Add `Super+N, Notifications, notifications` to `SHELL_DEFAULT`.
  - Shell-mode tooltips: Clock gets "Click: notifications", and Power gets "Click: Quick Settings".
  - Quick Settings itself is unchanged. Sound and Network already send Win+A through `chord`, and the overlay's keyboard hook lets injected keys pass (`LLKHF_INJECTED`), so Super+A stays select-all.
- [ ] **Step 4: Run them again.** Expected: PASS, then a full `cargo test`.
- [ ] **Step 5: Check in the VM.**
  - In shell mode, click Sound. Expected: Quick Settings opens (`b2-quick-settings.png`). Then click Power and expect the same.
  - Click the Clock, then press Super+N. Expected: the notification list opens both times (`b2-notification-list.png`).
  - Under Explorer: Clock still opens Windows' own notification centre, and Super+N is not bound by the overlay.
- [ ] **Step 6: Commit.** `git commit -m "Shell mode: bar status area opens Quick Settings and the notification list"`

### Task 8: Whole-session check and hand-off

- [ ] **Step 1: Build and copy.** Release-build both programs and copy them to the VM. Run the full `cargo test` and clippy one last time.
- [ ] **Step 2: Record one whole-session video.**
  - Set the host as the shell, sign in, and record only after the desktop is up.
  - The video shows: tray icons with left and right clicks; a toast card and a burst; a balloon; the notification list from the Clock and from Super+N; Quick Settings from Sound; a menu Restart (icons return, no window jump); an overlay kill (`StartOverlay`); and an installer-style RmShutdown (the tray window stays).
  - Blur and caption it as in the B1 tour. Save it as `docs/shell/evidence/video/b2-shell-mode-tour.mp4`.
- [ ] **Step 3: Update `docs/shell/findings.md`.**
  - Mark work-list items 3, 4, 14, 15, 16 and 17 "Done in B2", plus the Quick Settings part of item 6.
  - Add a section "## B2 checks in the VM" with a line per Review Focus item and the evidence names.
  - Note anything still open, for example the theme flash on Restart (Task 2 ruling) and `Shell_NotifyIconGetRect` still answering a fixed corner.
- [ ] **Step 4: Clean up the VM.** Run `shell_vm.py clear`, check that status is `explorer`, and shut "Windows 11" down. Don't touch "Windows 11 Test".
- [ ] **Step 5: Commit.** `git commit -m "Record the B2 checks in the shell findings, with screenshots and a video"`

## Not in this plan

- **`Shell_NotifyIconGetRect`** still answers the top-right corner. Apps that place a popup next to their icon may open it slightly off.
  - Fix: the overlay reports each icon's screen rectangle to the host.
  - When: only if a real app misplaces its window.
- **Toast actions and replies.** The listener is read-only (P7), so a click can only bring the app forward.
  - Fix: a sparse package for identity.
  - When: B3 or later.
- **Do Not Disturb and toast sounds.** Not handled.
- **Win+D and Win+X** stay unbound.
