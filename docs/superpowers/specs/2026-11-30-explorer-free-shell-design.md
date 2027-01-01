# Running Omarchy Overlay without Explorer: design

Status: approach chosen (probes first, then a separate shell host). Branch:
`explorer-free-shell`. Nothing here merges into main until the shell works.

## Intent

Matt wants to find out whether Omarchy Overlay can be the whole Windows desktop with
explorer.exe not running, and to pursue it fully, knowing it is a long project. Hiding
Explorer's visible parts while it keeps running is an acceptable end result **if the
probes show it is the better option**. The point of the first phase is to answer the
open questions with evidence rather than guesses.

What we already know (tested 2026-11-30 in the "Windows 11 Test" VM, with the overlay
set as the per-user Winlogon shell): the overlay started and Store apps ran, but:

- the bar's space reservation was refused (SHAppBarMessage is served by Explorer), so the bar never appeared;
- the wallpaper was plain grey (Explorer's desktop window draws it);
- "Tray icon unavailable" (no notification-area host);
- the Windows virtual-desktop follow failed;
- per-user fonts (JetBrains Mono NF) were not loaded;
- no menu opened at start; `GetShellWindow()` returned 0.

The overlay's workspaces, tiling and app launching do not depend on Explorer.

## Must-haves (Matt, 2026-11-30)

Notifications, volume control and keybinds must keep working, and there must be a
file manager. Windows' own versions are not required: Omarchy-style versions built
into the overlay (or a file manager that runs without Explorer) are fine. If Windows'
version of something needs Explorer, the question becomes whether the overlay can
provide its own. Everything else in Explorer does not matter to Matt.

## Goals

1. Answer each question in the probe list below with **yes / no / partly**, evidence
   (log, screenshot, or a short note of what was seen), and an estimate of the cost to
   support it.
2. Record the answers in one findings table, `docs/shell/findings.md`, kept current.
3. From the findings, write a recommendation: go explorer-free, or hide Explorer's
   visible parts while it keeps running. Matt makes the call. The hide-Explorer
   option is today's overlay plus hiding the taskbar, desktop icons and Start; it gets
   no probes of its own beyond the P11 numbers, because it already runs every day.
   (Builder's call.)

## Non-goals (for this phase)

- Shipping anything to users, adding menu rows, or changing the overlay's normal mode.
- Writing a file manager. We only find out whether File Explorer windows still open.
- A Start menu replacement. The overlay's menu and launcher already fill that role.
- Polish. Probes are throwaway quality: small, logged, and easy to delete.

## Anti-goals (failure even if it "works")

- Any change to Matt's laptop or to the HKLM (all-users) shell value. Probes run only
  in the two test VMs.
- A state where the VM account has no working desktop and no route back. Every probe
  run must be undoable from the Linux host without signing in (see Safety).
- Reusing names, paths or settings from the author's private build (AGENTS.md).

## Constraints

- Windows 11, build 26200, in the libvirt VMs. Probes use **"Windows 11"** (accounts
  Matt, admin; worktest, standard; probes run as worktest), because other sessions
  (other projects and the overlay's own test suites) use "Windows 11 Test" as
  worktest. Before starting a VM, check the other Claude sessions (ListAgents) and
  say which VM is in use. Shut the VM down after testing. Never sign in as the author's own account.
  Check first that "Windows 11" has the guest agent `scripts/vm.py` needs.
- Anything may be installed in the VM to test with, and breaking it is fine (Matt,
  2026-11-30). Take a libvirt snapshot before the first probe so the VM can be put
  back; deleting snapshots is left to Matt.
- The overlay build under test is the branch's own (main as of 2026-11-30), rebased
  as main moves. (Builder's call.)
- The shell is set per user: `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon`
  value `Shell`. No administrator needed. A standard account must be able to run it.
- Rust, the existing `windows` / `windows-sys` crates, the existing build
  (`cargo xwin build --release --target x86_64-pc-windows-msvc`, toolchain 1.99.1).
- The project is GPL-3.0. Cairo Desktop's ManagedShell (C#, open source) is the main
  prior art for rebuilding Explorer's tray and app-bar services; read it to learn how
  the protocols work. Check its license before copying any code.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen now)** | Probes first: one small throwaway test per open question in the VM, recorded in a findings table, then decide | Slower to show anything on screen; no work rests on guesses |
| **B (planned next)** | A separate shell host, `OmarchyShell.exe`, set as the Windows shell. It provides Explorer's services to other apps, then starts and supervises the overlay | Crash isolation: the overlay can crash without leaving a blank screen. A second program to maintain |
| C (rejected) | A "running as shell" mode inside OmarchyOverlay.exe | Less code, but one tiling bug takes down the whole desktop with nothing to recover it |

Matt chose A, with B planned. The probes are written as the first pieces of the B host
where that costs nothing extra, so they are not wasted.

## Where the probe code lives

A second binary in the same crate: `[[bin]] name = "OmarchyShell"`,
`path = "src/shell_host/main.rs"`. Each probe is a subcommand or a module the host
turns on with a flag, so one exe is pushed to the VM. Probe code may be rough; any
part kept for phase B is cleaned up then.

Results: `docs/shell/findings.md` (the table) and `docs/shell/evidence/` (screenshots,
logs). Screenshots follow the README rule: nothing private on screen.

## Safety (probe 0, done first)

Before any other probe:

1. **Switch from the host.** Scripts that set and clear the worktest account's `Shell`
   value through `scripts/vm.py ps` (runs as SYSTEM). If worktest is signed in, its
   hive is `HKU\<SID>`; if signed out, load `C:\Users\worktest\NTUSER.DAT` with
   `reg load`, edit, `reg unload`.
2. **Recover without a desktop.** Confirm that Ctrl+Shift+Esc (Task Manager, then
   File > Run new task > explorer) works with our shell, and that signing out (via
   Ctrl+Alt+Del) works. These are pressed from the host with `vm.py keys`.
3. **Fallback in the host itself.** If the host exits, crashes, or the overlay fails
   to start twice within a minute, the host starts explorer.exe. A watchdog that
   cannot be broken by the overlay.
4. **Sign in and out from the host.** worktest has no password, so the probes can
   sign it in with key presses and check what started.

## Probe list

Each probe answers one question. "Pass" is what a yes looks like.

| # | Question | How | Pass |
|---|---|---|---|
| P0 | Can we switch the shell and always get back? | Safety steps above | Shell set and cleared from the host; Task Manager and sign-out work with our shell |
| P1 | What does Explorer start that we must start? | Compare a normal sign-in with ours: Run and RunOnce keys (HKCU, HKLM), the Startup folders, logon scheduled tasks; check whether apps wait for Explorer's "shell ready" signal | A list of what is missed, and a host that starts it in the right order |
| P2 | Can our own `Shell_TrayWnd` collect tray icons? | Host creates a `Shell_TrayWnd` window, handles `WM_COPYDATA` with the notify-icon payload, broadcasts `TaskbarCreated`; test with a PowerShell NotifyIcon and with real apps (e.g. a VPN, Steam-like apps if installed) | Icons arrive, update and are removed; a click reaches the app's callback; balloon tips noted |
| P3 | Can we own the screen edges? | Host answers the app-bar messages (`SHAppBarMessage` arrives as `WM_COPYDATA` to `Shell_TrayWnd`) and sets the work area with `SPI_SETWORKAREA` | The overlay's bar reserves its space; a maximized app stops below the bar; works per monitor |
| P4 | Wallpaper and "the desktop window" | Host makes a bottom-most desktop window that draws the wallpaper; test whether `SetShellWindow` (undocumented user32) fixes `GetShellWindow() == 0` and what that broke (the menu not opening) | Wallpaper shown on every monitor; the overlay's menu opens at start |
| P5 | Per-user fonts | Load fonts listed under `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` with `AddFontResourceEx` | The bar and Terminal show JetBrains Mono NF |
| P6 | Keys and shell events (keybinds are a must-have) | Check that the overlay's own binds all work; check Win+R, Win+E, Win+X, Win+D, Alt+Tab, Win+Tab, and that `RegisterShellHookWindow` still sends window-created/destroyed events | A list of which keys die and whether the overlay's own binds cover each |
| P7 | Notifications (must-have) | Send a toast from PowerShell; open the notification center. If Windows' toasts need Explorer, test whether the overlay can read other apps' notifications itself (`UserNotificationListener`, which may need package identity) and show them Omarchy-style | Toasts reach the user, by Windows or by the overlay |
| P8 | System pop-ups (volume is a must-have) | Volume and brightness keys (do they still change the level, and can the overlay's own card take them?), network and Quick Settings flyouts, `ms-settings:` pages, UAC prompts, the lock screen, sleep | Volume keys work with the overlay's card; each other item: works / broken / covered by the overlay |
| P9 | A file manager (must-have) | Run `explorer.exe C:\` with our shell active: does it open a folder window without taking over as the shell? If not, try a file manager that does not need Explorer (for example the open-source Files app from winget). File dialogs inside apps | One file manager that opens, browses and closes without Explorer; file dialogs work |
| P10 | Session events | Sign out, restart and shut down from the overlay; monitor plug/unplug; display scale change; logon to a second session | Each one completes cleanly |
| P12 | WSL (optional) | With our shell and no Explorer: does `wsl.exe` run, do WSLg (Linux GUI) app windows appear, and does the overlay tile them? Needs nested virtualization (on in the host) | Works or not, noted. Not forced: if WSL is the worse option for anything, the Windows-side answer wins |
| P11 | Cost and benefit | Memory in use and time from sign-in to a usable desktop, with Explorer vs with our host | Two numbers each way |

Order: P0 first. Then a **no-code quick look** at P6–P8 with the shell set to a
plain program (cmd.exe), because those features live inside Explorer and may simply
not exist without it; if a must-have among them is impossible, the costly P2–P5 work
is not worth starting. Then P2–P5 (the pieces the earlier test showed broken), then
P1, P9–P11, then P12 if time allows. Before P4, reset the overlay's `welcomed` setting: its menu opens at start
only on the first run (`src/windows.rs`), so the earlier "no menu" result may have
been normal. A probe that finds a blocker for the whole idea (for example, toasts and
system pop-ups impossible and important) is reported to Matt straight away rather
than finishing the list.

## Phase B outline (to be planned after the findings)

`OmarchyShell.exe` is set as the user's shell. On sign-in it:

1. starts its watchdog (falls back to explorer.exe);
2. creates the desktop window (wallpaper), the `Shell_TrayWnd` tray and app-bar host,
   and the work area;
3. loads per-user fonts and runs startup apps;
4. starts OmarchyOverlay.exe and restarts it if it crashes (then falls back to Explorer);
5. offers the overlay its tray icons through a simple local channel, so the overlay's
   bar shows them (design decided after P2).

Turning shell mode on and off would become an overlay menu row and an install option,
and uninstall must clear the `Shell` value. None of this is decided until the findings
are in.

## Left to the builder

- Exact Win32 calls and message layouts per probe (ManagedShell and Microsoft's docs
  are the references).
- How each probe logs its result and how evidence is captured from the host.
- Order within the P1, P6–P11 group.
