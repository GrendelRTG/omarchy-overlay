# Shell Mode Foundation (Phase B, plan 1 of 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make a session with `OmarchyShell.exe` as the shell dependable (a watchdog that only falls back on real crashes, startup apps run once) and keep the must-have keys (volume, Win+E, Win+R), and find out whether Settings can open on demand.

**Architecture:** The host's restart rule stays a pure function in `supervisor.rs`, now told *how* the overlay exited (crash, clean exit, replaced by another copy) and whether the session is ending. The host tells the overlay it runs as the shell through an environment variable; the overlay then adds shell-only default binds after loading `binds.conf`. Startup changes stay in `startup.rs`. The Settings question is a time-boxed VM spike that only records findings.

**Tech Stack:** Rust 1.99.1, `windows-sys`, the libvirt VM "Windows 11" through `scripts/vm.py` and `scripts/shell_vm.py`.

**Spec:** `docs/superpowers/specs/2026-11-30-explorer-free-shell-design.md` (Phase B outline) and `docs/shell/findings.md` (Recommendation and Phase B work list, items 1, 5, 6, 8, 12). The other plans: B2 = tray icons and the notification card in the bar (items 3, 4); B3 = turning shell mode on and off, install and uninstall, app-bar, wallpaper and font extras (items 2, 7, 9, 10). Item 11 is a hardware test day for Matt.

## Global Constraints

- Branch `explorer-free-shell`, worktree `/home/matt/Projects/omarchy-overlay-explorer-free`. Not pushed or merged until Matt asks.
- Checks: `RUSTUP_TOOLCHAIN=1.99.1 cargo test` (179 + 16 today; counts only grow), `RUSTUP_TOOLCHAIN=1.99.1 cargo clippy --target x86_64-pc-windows-msvc --bins -- -D warnings`, host and overlay builds with `cargo xwin build --release --target x86_64-pc-windows-msvc`.
- VM work only in **"Windows 11"**, account worktest. Never Matt's laptop, never the author's own account, never the HKLM shell value. Check ListAgents before starting the VM; `shell_vm.py clear` and shut it down after each session. The VM boots with `hypervisorlaunchtype Off` on `{default}`; leave it.
- Normal mode (overlay under Explorer) must behave exactly as before: shell-only behaviour is gated on the environment variable `OMARCHY_OVERLAY_SHELL=1`, which only the host sets.
- AGENTS.md: no names, paths or settings from the author's private build; screenshots show nothing private, stock theme and background.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. The overlay menu's **Restart** under the host: the old copy exits 0 and a new copy takes over. Expected: the host waits on the new copy, counts nothing, never starts Explorer. (Task 2, `exit_kind` test + VM step.)
2. **Sign-out** while the host runs: the overlay exits as the session ends. Expected: the host does not start Explorer or a new overlay during logoff. (Task 2, `after_exit` test + VM step.)
3. A user whose `binds.conf` already binds **Super+E, Super+R or VolumeUp** to something else. Expected: their bind wins; the shell default for that key is dropped. (Task 4 test.)
4. A RunOnce entry with the **`!` prefix whose program is missing**. Expected: the value stays, so it is tried again next sign-in. (Task 3 test.)
5. **Windows restarts a dead host** while the overlay still runs. Expected: the new host waits on that overlay instead of starting a second one, and does not fall back. (Task 2 VM step.)

---

### Task 1: Settings and Store apps on demand (spike, item 1)

Time box: one VM session. Records findings only; no product code.

**Files:**
- Modify: `docs/shell/findings.md` (new row P13; Recommendation's "one real loss" paragraph if the answer changes it)
- Create: `docs/shell/evidence/p13-*.png` (only screens with nothing private)

- [ ] **Step 1:** Host as shell (`shell_vm.py set C:\Users\worktest\OmarchyOverlay\OmarchyShell.exe`, `signin`). From the guest agent in worktest's session (`vm.py interactive`): start `explorer.exe` with no arguments while the host's tray exists. Record whether it becomes a shell (taskbar, `Shell_TrayWnd` owner) or a plain window, then try `Start-Process ms-settings:display`.
- [ ] **Step 2:** Hand-over: make the host give up the shell the way the fallback does (`desktop::close`, `tray::close`, start Explorer). Trigger it with the real fallback: kill the overlay twice within a minute. Don't kill the host itself; that tests a different path (Task 2, check 4). With Explorer as the shell, open Settings (display page) and Calculator. Record time to window.
- [ ] **Step 3:** With Settings open, end Explorer (`Stop-Process -Name explorer`). Record: does the Settings window stay and work? Does the overlay keep tiling? Then restart the host (scheduled task, as in Task 4 of the probes) and check the bar is placed at top 0.
- [ ] **Step 4:** Fill row P13: question "Can Settings and Store apps open on demand?", answer yes/no/partly, evidence, cost. If yes, add work list item 13 for plan B3 ("Explorer on demand for Settings"); if no, keep the Recommendation as is. Ledger a ruling either way.
- [ ] **Step 5:** `shell_vm.py clear`, shut the VM down, commit `docs/shell`.

### Task 2: Watchdog that knows how the overlay exited (item 12)

**Files:**
- Modify: `src/shell_host/supervisor.rs`
- Modify: `src/shell_host/main.rs` (`supervise`, `run`)
- Modify: `src/shell_host/tray.rs` (`window_proc`: session end)

**Interfaces:**
- Produces (supervisor.rs, pure):
  - `pub enum Exit { Crashed, Clean, Replaced }`
  - `pub enum Action { StartOverlay, Adopt, StartExplorer, Stop }` (replaces the old two-variant enum)
  - `pub fn exit_kind(code: Option<i32>, other_running: bool) -> Exit` — another copy running → `Replaced`; `Some(0)` → `Clean`; anything else → `Crashed`.
  - `pub fn after_exit(exit: Exit, ending: bool, failures: &mut Vec<u64>, now: u64) -> Action` — `ending` → `Stop`; `Replaced` → `Adopt`; `Clean` → `StartExplorer` (the user chose Exit; Explorer gives them a desktop); `Crashed` → push `now`, then the existing two-within-60-s rule (`decide`, kept private).
- Produces (tray.rs): `pub static ENDING: AtomicBool`, set on `WM_ENDSESSION` with `wparam != 0`.

- [ ] **Step 1: Write the failing tests** in `supervisor.rs`, replacing the four `decide` tests with:

```rust
#[test] fn a_crash_restarts() { let mut f = vec![]; assert_eq!(after_exit(Exit::Crashed, false, &mut f, 100), Action::StartOverlay); }
#[test] fn two_crashes_within_a_minute_fall_back() { let mut f = vec![100]; assert_eq!(after_exit(Exit::Crashed, false, &mut f, 150), Action::StartExplorer); }
#[test] fn crashes_far_apart_keep_restarting() { let mut f = vec![100]; assert_eq!(after_exit(Exit::Crashed, false, &mut f, 400), Action::StartOverlay); }
#[test] fn a_restart_from_the_menu_is_adopted_not_counted() { let mut f = vec![100]; assert_eq!(after_exit(Exit::Replaced, false, &mut f, 110), Action::Adopt); assert_eq!(f, vec![100]); }
#[test] fn exit_from_the_menu_hands_over_to_explorer() { assert_eq!(after_exit(Exit::Clean, false, &mut vec![], 0), Action::StartExplorer); }
#[test] fn nothing_starts_while_the_session_ends() { assert_eq!(after_exit(Exit::Crashed, true, &mut vec![], 0), Action::Stop); }
#[test] fn exit_kinds() {
    assert_eq!(exit_kind(Some(0), true), Exit::Replaced);
    assert_eq!(exit_kind(Some(0), false), Exit::Clean);
    assert_eq!(exit_kind(Some(-1), false), Exit::Crashed);
    assert_eq!(exit_kind(None, false), Exit::Crashed);
}
```

- [ ] **Step 2:** `RUSTUP_TOOLCHAIN=1.99.1 cargo test --bin OmarchyShell supervisor` — Expected: FAIL to compile (`after_exit`, `Exit`, `exit_kind` not found).
- [ ] **Step 3:** Implement `Exit`, `Action`, `exit_kind`, `after_exit` in `supervisor.rs` (derive `Debug, PartialEq, Eq`).
- [ ] **Step 4:** Same command — Expected: PASS, then the whole suite.
- [ ] **Step 5:** Wire the host (Windows-only, checked by clippy and the VM):
  - `main.rs`: `fn running_overlay(wait: Duration) -> Option<HANDLE>` polls `FindWindowW("OmarchyOverlay.Main")` every 250 ms up to `wait`, then `GetWindowThreadProcessId` and `OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION)`. The class name is copied from `src/windows.rs` `MAIN_CLASS` with a comment saying so.
  - `supervise`: at start, adopt `running_overlay(Duration::ZERO)` if any (a host Windows restarted). Otherwise spawn with `.env("OMARCHY_OVERLAY_SHELL", "1")`. After each exit: `other = running_overlay(Duration::from_secs(5))`, `exit_kind(code, other.is_some())`, then `after_exit(.., ENDING.load(..), ..)`; `Adopt` waits on the handle (`WaitForSingleObject`, then `GetExitCodeProcess` for the code); `Stop` returns; `StartExplorer` does what the fallback does today. Log each decision.
  - `tray.rs` `window_proc`: `WM_QUERYENDSESSION` returns 1; `WM_ENDSESSION` with `wparam != 0` sets `ENDING`.
- [ ] **Step 6:** Clippy (Global Constraints) — Expected: no warnings. Build the host and overlay; push both to `C:\Users\worktest\OmarchyOverlay\`.
- [ ] **Step 7: VM checks** (host as shell, `signin`), each read from `shell.log`:
  1. `Stop-Process -Name OmarchyOverlay -Force` once → "starting overlay", no Explorer.
  2. Overlay menu → Restart (key presses via `vm.py keys`, or post the bind) → "adopted", no Explorer, one overlay window.
  3. Overlay menu → Exit → Explorer starts (taskbar visible).
  4. Fresh sign-in, kill the host process → record whether Windows starts a new host; if it does, its log shows "adopted" and there is still one overlay.
  5. Sign out from the overlay menu → no "starting Explorer" or "starting overlay" line after the session-end line.
- [ ] **Step 8:** Update P0 in `docs/shell/findings.md` with check 4's answer and strike item 12 from the work list (mark done). `shell_vm.py clear`, shut down, commit.

### Task 3: Startup apps run once, with RunOnce prefixes (item 8)

**Files:**
- Modify: `src/shell_host/startup.rs`
- Modify: `src/shell_host/main.rs` (before the fallback starts Explorer)

**Interfaces:**
- Produces: `pub fn run_once_command(raw: &str) -> (String, bool)` — strips any mix of leading `!` and `*`; the bool is true when `!` was present (delete the value only after the program starts).
- Produces (Windows): `pub fn mark_run()` — writes the volatile registry key Explorer checks before running startup apps a second time in a session (shape found in Step 4).

- [ ] **Step 1: Write the failing tests** in `startup.rs`:

```rust
#[test] fn run_once_prefixes_are_stripped() {
    assert_eq!(run_once_command("!C:\\a.exe /x"), ("C:\\a.exe /x".to_string(), true));
    assert_eq!(run_once_command("*C:\\a.exe"), ("C:\\a.exe".to_string(), false));
    assert_eq!(run_once_command("*!C:\\a.exe"), ("C:\\a.exe".to_string(), true));
    assert_eq!(run_once_command("C:\\a.exe"), ("C:\\a.exe".to_string(), false));
}
```

- [ ] **Step 2:** `cargo test --bin OmarchyShell startup` — Expected: FAIL (not found).
- [ ] **Step 3:** Implement `run_once_command`. In `run()`: values without `!` are deleted before starting, as now; `!` values are deleted only when `start` returns true (Review Focus 4). `startup_entries` gets the stripped commands.
- [ ] **Step 4:** PASS, whole suite. Then in the VM, signed in with Explorer as the shell, list `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo` recursively and note the subkey Explorer creates once it has run startup apps (expected: `<id>\StartupHasBeenRun`). Implement `mark_run()` to create that shape with `REG_OPTION_VOLATILE`; call it at the end of `startup::run` and nowhere else.
- [ ] **Step 5: VM check:** with a probe Run entry that appends a line to a file, sign in with the host, then trigger the fallback (kill the overlay twice within a minute). Expected: the file has one line, not two, and Dropbox has one set of processes. If Explorer still runs them, ledger a ruling and leave `mark_run` out (delete it, don't keep dead code).
- [ ] **Step 6:** Ruling to ledger: no start-up delay; the host already starts startup apps on its own thread after the tray exists and the overlay is up in 0.4 s (P11). Update the P1 row and work list item 8; clear the VM, shut down, commit.

### Task 4: Volume keys and shell-only binds (items 5, 6)

**Files:**
- Modify: `src/binds.rs`, `src/commands.rs` (`repeats`), `src/config_folder.rs` (after binds load)

**Interfaces:**
- Produces (binds.rs):
  - Key names `VolumeUp` 0xAF, `VolumeDown` 0xAE, `VolumeMute` 0xAD in `NAMES`; `Key::parse` accepts these three with no modifier; `warning()` returns `None` for them.
  - `pub const SHELL_DEFAULT: &str` with exactly these lines:
    ```
    VolumeUp, Volume up, volume-up
    VolumeDown, Volume down, volume-down
    VolumeMute, Sound on or off, mute
    Super+E, File manager, app files
    Super+R, Run a program, apps
    ```
  - `pub fn with_shell_defaults(binds: Vec<Bind>) -> Vec<Bind>` — appends each `SHELL_DEFAULT` bind whose key is not already bound (user binds win), `line` 0.
  - `pub fn shell_mode() -> bool` — `OMARCHY_OVERLAY_SHELL` is `1`.
- Consumes: Task 2 sets `OMARCHY_OVERLAY_SHELL=1` on the overlay it starts.

- [ ] **Step 1: Write the failing tests** in `binds.rs`:

```rust
#[test] fn volume_keys_need_no_modifier() {
    let key = Key::parse("VolumeUp").unwrap();
    assert_eq!((key.modifiers, key.vk), (0, 0xAF));
    assert_eq!(key.label(), "VolumeUp");
    assert_eq!(key.warning(), None);
    assert!(Key::parse("A").is_err());
}
#[test] fn shell_defaults_fill_only_free_keys() {
    let user = parse("Super+E, My files, app files\n").unwrap();
    let all = with_shell_defaults(user);
    assert_eq!(all.iter().filter(|b| b.key == Key::parse("Super+E").unwrap()).count(), 1);
    assert_eq!(all.iter().find(|b| b.key == Key::parse("Super+E").unwrap()).unwrap().description, "My files");
    assert!(all.iter().any(|b| b.key == Key::parse("VolumeMute").unwrap()));
    assert_eq!(all.len(), 5);
}
#[test] fn normal_defaults_leave_explorer_keys_to_windows() {
    assert!(defaults().iter().all(|b| b.key != Key::parse("Super+R").unwrap() && b.key.vk != 0xAF));
}
```

And in `commands.rs` tests: `assert!(parse("volume-up").unwrap().repeats()); assert!(!parse("mute").unwrap().repeats());`

- [ ] **Step 2:** `cargo test --bin OmarchyOverlay binds` and `commands` — Expected: FAIL (names not found / repeats false).
- [ ] **Step 3:** Implement the key names, the parse exception, `SHELL_DEFAULT`, `with_shell_defaults`, `shell_mode`, and `repeats()` also true for the `Action` ids `volume-up` and `volume-down` (`shortcuts::ACTIONS[index].id`). In `config_folder.rs`, after `binds` is loaded: `let binds = if binds::shell_mode() { binds::with_shell_defaults(binds) } else { binds };`.
- [ ] **Step 4:** PASS, whole suite, clippy.
- [ ] **Step 5: VM check** (host as shell, rebuilt overlay): VolumeUp/VolumeDown/VolumeMute via `vm.py keys KEY_VOLUMEUP` etc. change the level (read with the Core Audio PowerShell snippet from Task 9 of the probes) and show the overlay's OSD; Super+E opens a File Explorer window; Super+R opens the app picker; the Keybinds page lists the five. Then the same overlay under Explorer (`shell_vm.py clear`, `signin`): Super+E opens Explorer through Windows as before and the volume keys show Windows' own flyout (the shell defaults are absent).
- [ ] **Step 6:** Update rows P6 and P8 and work list items 5 and 6 (Super+A stays the Omarchy select-all bind; reaching Quick Settings moves to plan B2 with the bar's status area). Screenshot of the Keybinds page if nothing private shows. Clear the VM, shut down, commit.

### Task 5: Whole-session check and hand-off

- [ ] **Step 1:** One fresh sign-in with the host: bar at top 0, startup apps once, volume keys, Super+E, Super+R, a crash restart, menu Restart, sign out — all in one run, read from `shell.log` and the screen.
- [ ] **Step 2:** Update the findings Recommendation if Task 1 changed the Settings answer; check the work list marks match what was done.
- [ ] **Step 3:** `shell_vm.py clear`, shut the VM down, full suite and clippy, commit. Report to Matt with the rulings, then write plan B2.
