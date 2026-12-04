# Explorer-free shell: findings

Answers to the probe questions in
`docs/superpowers/specs/2026-11-30-explorer-free-shell-design.md`. Probes run in the
"Windows 11" VM (build 26200) as the standard account worktest. Screenshots live in
`docs/shell/evidence/`. Screen recordings are kept out of the repo and attached to the
pull request.

| # | Question | Answer (yes/no/partly) | Evidence | Cost to support |
|---|---|---|---|---|
| P0 | Can we switch the shell and always get back? | yes | `scripts/shell_vm.py set C:\Windows\System32\cmd.exe` then `signin`: worktest came up with only a console, no explorer.exe, grey background (`p0-cmd-shell.png`). Ctrl+Shift+Esc opened Task Manager, with "Run new task" (`p0-task-manager.png`). Ctrl+Alt+Del showed Lock / Sign out / Task Manager (`p0-ctrl-alt-del.png`). `clear`, then Sign out: worktest signed back in to a normal Explorer desktop (`p0-cleared.png`). Watchdog (`OmarchyShell.exe` as the shell): it started the overlay; killing the overlay twice within a minute made it start Explorer (`shell.log`: "overlay exited twice within a minute; starting Explorer", `p0-watchdog-fallback.png`). Killing the host itself: in the first run nothing restarted it and the overlay kept running; in a later run (Task 8), killing the host and then the overlay from the guest agent did get a new host started. `AutoRestartShell` was 1 both times, and why the runs differ is not known. The new host found the old overlay still up, each overlay it started exited 0 as a second instance, and the watchdog counted those as failures and started Explorer. After the host was killed, Ctrl+Shift+Esc still opened Task Manager with "Run new task" (`p0-watchdog-host-killed.png` was captured black, so it does not show this). Phase B: work list item 12. B1 (the watchdog rework) changed the host to tell exits apart, and the VM confirms each case in `shell.log`: the menu's Restart logs "(Replaced): Adopt" and the host keeps the new copy; one kill logs "(Crashed): StartOverlay"; two kills within a minute log "(Crashed): StartExplorer"; the menu's Exit logs "(Clean): StartExplorer" and the taskbar comes back (`b1-after-exit-confirm.png`, `b1-after-exit.png`); a sign-out logs "session ending" and nothing is started after it; a Restart 9 s after a crash is adopted, with no fallback. Before B1, the same Restart ended in "overlay exited twice within a minute; starting Explorer" (`b1-before-restart.png`). Killing the host: Windows started a new one in under a second every time in B1, and it adopted the running overlay (same process id), skipped the startup apps and the bar stayed at the top. | None: the switch is one per-user registry value, and Windows' own Ctrl+Alt+Del and Task Manager do not need Explorer. Windows restarted a killed host every time in B1 (once not, during the probes), so the host still must stay small |
| P1 | What does Explorer start that we must start? | yes, the host now starts it | With cmd.exe as the shell, the Dropbox app (a Run-key entry) did not start; it appeared as soon as Explorer was back. What a normal sign-in starts for worktest (`Win32_StartupCommand` and the keys): HKLM `Run` SecurityHealth (`%windir%\system32\SecurityHealthSystray.exe`), the 32-bit HKLM `Run` (WOW6432Node) Dropbox, HKCU `Run` OneDriveSetup, two machine-wide `RunOnce` Edge/Copilot clean-ups, and empty Startup folders. `startup.rs` reads both `Run` keys (and the 32-bit one), HKCU `RunOnce`, both Startup folders and `StartupApproved`, and starts each after the tray window exists. With probe entries added (a Run entry, a RunOnce entry, a Startup-folder shortcut, and a Run entry turned off in `StartupApproved`), `shell.log` after a sign-in shows, in order: the RunOnce entry (and its value deleted), SecurityHealth, Dropbox, OneDriveSetup failing with "cannot find the file" (the file is not in this Windows build; Explorer would fail too), the Run entry, the shortcut, and "1 turned off"; each probe wrote its file within a second and the turned-off one did not. No app waited for Explorer: SecurityHealthSystray added its Windows Security tray icon at once, and Dropbox kept running (7 processes) and an icon with an empty tip, probably Dropbox's, arrived 6 seconds later. OneDrive itself is not installed for worktest, so it was not tested. Explorer started mid-session (the watchdog's fallback) also ran the startup lists: it used up a RunOnce entry the moment it started. B1: the host honours the `!` and `*` prefixes on RunOnce value names, and after its run it writes Explorer's own per-session markers (`SessionInfo\<session>\StartupHasBeenRun` and `RunStuffHasBeenRun`, volatile keys under HKCU). Before: after the fallback, a probe Run entry had run twice (probe count 2). After: count 1, both for the fallback Explorer and for a host Windows restarted, which logs "startup: already run in this session" | Small: ~250 lines, done. Left: machine-wide `RunOnce` is only logged (a standard user cannot delete it; Explorer runs it only for administrators); no start-up delay (none was needed in the VM); test OneDrive on a real account |
| P2 | Can our own `Shell_TrayWnd` collect tray icons? | yes | The host's hidden `Shell_TrayWnd` window received every app's `Shell_NotifyIcon` call (`WM_COPYDATA`, `dwData` 1) in `shell.log`: Add, Modify (a tip change) and Delete from a PowerShell `NotifyIcon`; Add from PowerToys (its main icon, Awake and Command Palette) started after the host; Everything, started *before* the host, re-added its icon the second the host broadcast `TaskbarCreated`, and its Delete arrived on `everything.exe -exit`; the overlay's own icon arrived too. Clicks sent back with `OmarchyShell.exe --click` (`PostMessage` of the button messages to the icon's callback): the NotifyIcon logged "clicked Left", Everything opened its menu (`p2-click-everything.png`), PowerToys opened its quick-access flyout (`p2-click-powertoys.png`). Every icon in these tests used version 0; none asked for an icon rect. Later, Windows Update's own reminder icon added itself with version 4 (`SetVersion` accepted), so phase B must send version 4 clicks too. One empty Modify (window 0) was refused, as Explorer would. Balloon tips not tested | Small to medium: the receiving side is ~150 lines and done. Phase B: draw the icons in the overlay's bar (`hIcon` is a 32-bit handle usable from the overlay), pass clicks and the cursor point, and drop icons whose window has died (a killed app sends no Delete) |
| P3 | Can we own the screen edges? | yes (one monitor; a second could not be tested) | Before: with the host's tray window answering nothing for app bars, the overlay logged "Windows refused the top bar reservation" and retried about 120 times a minute. After (`appbar.rs` answering `SHAppBarMessage`, `WM_COPYDATA` `dwData` 0): `shell.log` shows "appbar: new bar" and "placed at Rect { 0, 0, 1920, 30 }" a second after the overlay starts, and the overlay logs no refusal. The bar draws (`p3-bar.png`), the work area becomes 0,30–1920,1080, a maximized Notepad's rect is -8,22–1928,1088 (the work area plus Windows' usual 8-pixel invisible frame, so its visible top is right under the bar, `p3-notepad-max.png`), and overlay tiles start at y = 40 (bar plus gap, `p3-tiles.png`). Second display: with `heads='2'` on the VM's virtio-vga device, Windows still saw one display (the VirtIO GPU display driver drives one head) and dropped to 1024×768; the work area followed (0,30–1024,768). A bar whose app died is dropped on the next app-bar message: before that fix, an overlay the host restarted was placed at 0,30–1920,60 under its dead predecessor; after it, at 0,0–1920,30 (`shell.log`). The per-monitor arithmetic has a unit test (`a_bar_only_shrinks_its_own_monitor`); a second display is untested | Small: ~150 lines for the message handling and ~50 for the edge arithmetic, done. Left for phase B: auto-hide bars (`ABM_SETAUTOHIDEBAR` is refused), `ABN_FULLSCREENAPP` for full-screen games and video, re-placing bars on a display change, and a real second-monitor test (QXL or a physical PC) |
| P4 | Wallpaper and "the desktop window" | yes, except per-monitor wallpapers | The host now creates a bottom-most `Progman` window over the virtual screen and calls `SetShellWindow` (loaded with `GetProcAddress`): `shell.log` "SetShellWindow ok; GetShellWindow() = 0x100a4", and a PowerShell `GetShellWindow()` in worktest's session returns that `Progman` window, owned by `OmarchyShell` (unelevated, as worktest). With `welcomed` reset, the overlay's menu opened at first start (`p4-first-run.png`; the background is black because worktest's wallpaper was a 32×32 black image from earlier tests). `SystemParametersInfoW(SPI_SETDESKWALLPAPER)` from worktest's session succeeded and the window repainted with the stock picture at once (`p4-wallpaper.png`); without Explorer, Windows stored the image path rather than rewriting `TranscodedWallpaper`. The overlay's theme backgrounds use that same call. Its per-monitor wallpapers do not: `IDesktopWallpaper` fails with `REGDB_E_CLASSNOTREG`, because Explorer registers that class while it runs. The elevated → unelevated launch was not run: worktest is a standard account, so the overlay cannot run elevated in its session; what `launch_unelevated.rs` needs (a shell window whose process is the unelevated user) is shown above | Small: ~200 lines, done. Phase B: honour `WallpaperStyle` (only Fill is drawn), draw per-monitor pictures from the overlay's own setting instead of `IDesktopWallpaper`, and run the elevated launch on an admin account |
| P5 | Per-user fonts | yes, with no shell code | JetBrains Mono Nerd Font installed for worktest only, the way Windows' "Install" does it: the files in `%LOCALAPPDATA%\Microsoft\Windows\Fonts` and their full paths under `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` (by hand: Explorer's Install verb and the Settings fonts page are not there without Explorer). The overlay's bundled `fonts` folder was moved aside so it had to use the installed font. After a sign-in with the shell host, which has no font code: GDI's `InstalledFontCollection` in worktest's session lists "JetBrainsMono NF", the overlay logs "using the Windows font JetBrainsMono NF" and its bar icons draw, and Windows Terminal set to "JetBrainsMono Nerd Font" draws in it with no missing-font warning (`p5-terminal-font.png`). Windows loads per-user fonts at sign-in itself; Explorer is not involved. A font loader (`AddFontResourceExW` over the registry list) was written, then dropped as unneeded | None at sign-in. Phase B: installing a font mid-session needs whatever installs it (the P9 file manager's Install action) to copy the file, write the registry value and call `AddFontResourceExW` plus `WM_FONTCHANGE`, as Explorer's Install verb does |
| P6 | Keys and shell events | partly | cmd.exe shell: Win+R, Win+E, Win+X, Win+D, Win+N and Win+Tab do nothing; the letter is typed into the focused window (`p6-keys-cmd-shell.png`). Win+A still opens Quick Settings (served by ShellHost, not Explorer). Overlay shell: Super+Enter, Super+Space (menu), Super+1/2 all work, and a new Terminal window was tiled at once, so window events still arrive (`p6-keys-overlay-shell.png`); Super+Tab and Super+A are the overlay's own binds; Win+R/E/D/X/N still do nothing. B1: in shell mode the overlay adds Super+E (File Explorer) and Super+R (the app launcher) unless `binds.conf` already binds those keys. Before, both did nothing (`b1-before-super-e.png`, `b1-before-super-r.png`); after, Super+E opened a File Explorer window and Super+R the launcher (`b1-after-super-e.png`, `b1-after-super-r.png`). With Explorer as the shell the defaults are not added and Win+E opens Explorer as usual. | Done for Win+R and Win+E. Super+A stays the overlay's select-all bind; reaching Quick Settings moves to plan B2 with the bar's status area. Win+D, Win+X and Win+N stay unbound |
| P7 | Notifications | Windows: no. Overlay version: yes | A WinRT toast from PowerShell is accepted (`Show` succeeds, setting Enabled) and lands in the notification history, but nothing draws it, with cmd.exe or the overlay as the shell; ShellExperienceHost is not running. With Explorer the same toast shows (`p7-p8-explorer-baseline.png`). Overlay side (Task 9, overlay as the shell, no Explorer): `UserNotificationListener` from unpackaged PowerShell as worktest: `GetAccessStatus()` and `RequestAccessAsync()` both return Allowed, and `GetNotificationsAsync(Toast)` returned all 5 toasts in the history with their app name ("Windows PowerShell") and text, including one sent a moment earlier ("Probe P7 / Read back by the listener"). So the overlay can read every app's toasts and draw them itself. The change event (`add_NotificationChanged`) fails with 0x80070490 "Element not found": it needs package identity, so an unpackaged overlay must poll and compare notification IDs. | Medium: an overlay notification card (~300 lines) that polls `GetNotificationsAsync` about once a second and shows new IDs; dismissing calls `RemoveNotification`. Phase B: action buttons and replies cannot be sent back through the listener (it is read-only), so a click can only open the app; a sparse package for identity would give the change event, not needed to start |
| P8 | System pop-ups (volume, Settings, Store apps) | Volume: Windows no, overlay yes (bound in B1). Settings and Store apps: partly (P13) | Volume keys: level stayed 86 → 86 with cmd.exe and with the overlay; with Explorer the same keys moved it 86 → 90 and showed the flyout (`p7-p8-*.png`). Overlay side (Task 9): a `WH_KEYBOARD_LL` hook (the hook type the overlay uses) in worktest's session with no Explorer saw the volume keys as VK 0xAE, 0xAF, 0xAD, and `IAudioEndpointVolume` stepped the level on each: 95 → 90 → 85 → 90, then mute on and off; the overlay's bar showed the muted icon (`p8-volume-keys-muted.png`). Quick Settings (Win+A) works without Explorer. UAC prompts work (secure desktop credential prompt). Lock (Win+L and `LockWorkStation`) did nothing here; Task 10 found the cause: the test account's `ForceAutoLogon=1` (used so it signs itself in) turns locking off. With it set to 0, locking works under the host (P10). `ms-settings:` pages and packaged (Store/UWP) apps do not open: `Start-Process ms-settings:display` fails with 0x80040900, and `IApplicationActivationManager.ActivateApplication` for Settings and for Calculator each starts the app's process, waits about 45 seconds and returns 0x80040900 with no window (`p8-settings-cmd-shell.png`). Their windows are hosted by Explorer's immersive shell, which is not there. Packaged desktop (Win32) apps such as Windows Terminal open normally. Sleep is P10. | Volume: small. The overlay already has `volume-up`/`volume-down`/`mute` commands, an OSD and Core Audio code; phase B adds the key names VolumeUp/VolumeDown/VolumeMute (VK 0xAF/0xAE/0xAD) to `binds.rs` and lets those keys bind without Super or Alt. Settings and Store apps: large, no fix found. A user who needs one (Settings, Calculator, Photos, Store) must switch back to Explorer, or phase B tests starting Explorer for them and closing it after. Classic Control Panel applets do open (`control.exe mmsys.cpl` Sound, `ncpa.cpl` Network Connections, `appwiz.cpl` Programs and Features; `sysdm.cpl` asks for an admin password, as it does with Explorer; `desk.cpl` forwards to Settings and fails), `p8-control-panel.png`; the folder-style ones run in a separate explorer.exe that opened only a window, with no taskbar. The overlay's menu can point its settings entries at these. B1: VolumeUp, VolumeDown and VolumeMute are bind keys, need no Super or Alt, repeat while held, and shell mode binds them by default. Before, the keys did nothing (`b1-before-volume-up.png`); after, the overlay's OSD showed "Volume 95%" and "Muted" (`b1-after-volume-up.png`, `b1-t5-mute.png`) and the Keybinds page lists them (`b1-after-keybinds-volume.png`). With Explorer as the shell Windows' own flyout still shows (`b1-normal-volume-up.png`) |
| P9 | A file manager | yes: File Explorer as a plain app | With the host as shell, `explorer.exe C:\` opened a "Local Disk (C:) - File Explorer" window in a separate explorer.exe process, twice. The host kept the shell window and `Shell_TrayWnd` (its log still named itself), no taskbar or desktop appeared, and opening Explorer windows did not re-run the startup apps (one SecurityHealthSystray before and after). Typing a path in the address bar navigated; Alt+F4 closed the window. On a tiling workspace the overlay tiled it like any other window (`p9-explorer-tiled.png`). Notepad's Open dialog opened a file and its Save As dialog worked (`p9-save-dialog.png`): common dialogs run inside the app, not in Explorer. Because Explorer works this way, the Files app (step 2) was not tried | None to open folders. Phase B: Win+E (P6) binds to `explorer.exe`; the Install action for fonts (P5) and the Settings-backed Explorer pages (P8) are the gaps |
| P10 | Session events | yes, after one host fix | Sign out from the overlay's menu: Winlogon logged off (7002) and auto sign-in started a new host and overlay. Restart from the menu: back with the overlay in 21 s (boot 22:10:35, host 22:10:40, overlay 22:10:41). Shut down from the menu: the VM was off in 6 s; after a start the overlay was up in 31 s. Display scale 100% → 125% (`DisplayConfigSetDeviceInfo`): the host placed the bar at 0,0 → 1536,30, the screen width divided by 1.25, because `OmarchyShell.exe` was not DPI-aware and saw scaled coordinates. Fixed by the same `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` call the overlay makes: after a restart at 125% the bar is placed at 0,0 → 1920,37 and covers the screen (`p10-scale-125.png`). Scaling back to 100% while signed in left the overlay's bar at its 125% size; Explorer does the same (`p10-explorer-bar-after-scale-down.png`), so that is an existing overlay bug, not a shell one. Fast user switching: worktest locked (`LockWorkStation`), Matt signed in to Explorer in session 2, then the switch back; worktest's host and overlay kept running in session 1 (same start time), handled tray messages meanwhile, and the menu opened afterwards (`p10-after-user-switch.png`). With `ForceAutoLogon` off, Win+L also locks worktest's session with the overlay running, and unlocking returns to the same desktop. Monitor plug and unplug were not tested: the VM's VirtIO GPU has one output (P3) | Small. The DPI fix is in. Phase B: rebuild the bar on a live scale-down (overlay bug, also on main); a ForceAutoLogon test account cannot lock |
| P11 | Cost and benefit | yes: the host is faster and lighter than Explorer | Three automatic sign-ins as worktest each way, medians, timed from Winlogon's logon event (7001) to the overlay process start, and total committed memory about 65 s after logon (`\Memory\Committed Bytes`). Explorer (overlay started from a temporary `Run` entry): overlay +5.3 s (5.0–5.6), 2675 MB (2670–2693). Host: overlay +0.4 s (all three), 2149 MB (2145–2150); the host log shows the bar placed about 1 s after logon. Explorer holds `Run` entries back for several seconds after sign-in, which is most of its 5 s. Timed from logon rather than from pressing Enter, because worktest signs in automatically; Explorer has no bar-placement log to compare. | None: about 5 s and 525 MB saved per sign-in. |
| P12 | WSL (optional) | partly: WSL 1 works under the host; WSL 2 and its Linux GUI apps (WSLg) could not be tested in this VM | Installed with DISM features (`Microsoft-Windows-Subsystem-Linux`, `VirtualMachinePlatform`) and Microsoft's signed WSL 3.0.5 MSI, because `wsl --install` as SYSTEM fails. The first restart after enabling the features ended in Windows recovery ("couldn't be repaired"); the next boot worked. WSL 2 then refused to start (`HCS_E_HYPERV_NOT_INSTALLED`): Windows' hypervisor does not come up inside this KVM guest, so WSL 2 needs real hardware or a different VM setup. With `wsl --set-default-version 1`, worktest under the host installed Ubuntu (`--web-download`), ran `uname -a` as root (4.4.0-26100-Microsoft), and the Ubuntu console window tiled beside Notepad (`p12-wsl1-tiled.png`). WSLg needs WSL 2, so whether its windows tile is untested. | None found for WSL 1: `wsl.exe` and its console window need nothing from Explorer. WSL 2 and WSLg: unknown until tried on hardware; a WSLg window is an ordinary top-level window (an `msrdc.exe` RemoteApp window), so there is no known reason it would differ. Not worth more VM work. |
| P13 | Can Settings and Store apps open on demand? | partly: with Explorer started, yes; without it, no | With the host as the shell, `explorer.exe` started from the guest stays a plain File Explorer process: the shell window and `Shell_TrayWnd` stay with `OmarchyShell`, and `ms-settings:display` then starts SystemSettings, which gets no window and exits within about 30 s (`b1-after-settings.png`). After the watchdog's fallback (Explorer as the full shell, `b1-after-fallback.png`), Settings opened in 557 ms and Calculator in 357 ms (`b1-after-explorer-settings.png`). Ending that Explorer left both apps open and working, and Windows restarted the host, which put the bar back (`b1-after-explorer-ended.png`). So the apps need Explorer only while they start, but Explorer must own the shell window, which a plain `explorer.exe` run does not take while the host holds it. | Medium, plan B3: when the user opens Settings or a Store app, the host gives up the shell window, starts Explorer, waits for the window, then ends Explorer and takes the shell back; the taskbar flash and the startup markers (P1) need care. Work list item 13 |

## Recommendation

**Go explorer-free, as an opt-in shell mode. Keep hiding Explorer as the default.**

Every must-have works without Explorer, through the overlay's own version where
Windows' needs Explorer:

- Notifications: Windows draws nothing (P7), but the overlay can read every toast
  through `UserNotificationListener` and show its own card.
- Volume: the keys do nothing without Explorer (P8), but a keyboard hook of the
  type the overlay uses saw them and Core Audio changed the level. Since B1 the
  overlay binds them in shell mode and shows its OSD.
- Keybinds: the overlay's own binds all work (P6); since B1 shell mode also binds
  Super+R and Super+E. Windows' Win+D, Win+X and Win+N stay dead.
- File manager: File Explorer still opens as a plain window, with no taskbar or
  desktop (P9).

What explorer-free buys (P11): the overlay starts about 5 s sooner after sign-in,
and the machine uses about 525 MB less memory. There is also no taskbar, Start or
desktop to hide and keep hidden.

The one real loss was: **the Settings app and Store apps (Calculator, Photos, Store)
did not open** (P8) unless Explorer was running. B3 fixed that, with a trade-off. When
you open one, the host starts Explorer and lets it be the shell. It **stays** the shell
for as long as the app is open, and ends about 1 s after the last Store app closes
(`b3-settings-opened.png`, `b3-after-visit-bar-back.png`). It cannot end sooner:
Windows suspends a Store app about 60 s after the Explorer that showed it ends (VM-F:
61.7 s), and a suspended app is dead to input. Ending Explorer with the app open also
could not be made safe (the debug switch that stops the suspension makes the next
visit's Explorer crash).

Measured in the VM (VM-G, VM-H, VM-I):

- Settings opens 2.9 to 3.2 s after the click (a cold start; the page content is
  there about 4.6 s after).
- The screen goes black for 0.5 to 1.1 s when Explorer starts, and for 0.15 to 0.7 s
  when it ends.
- The host is back about 1.1 to 1.4 s after the last Store app closes, and the desktop
  is steady about 2.3 s after.
- During the stay the overlay's bar, wallpaper and Explorer's auto-hidden taskbar stay
  as they were. The tray loses the Windows Security icon until the host is back. Explorer
  is the shell in that time.
- A Store app already open when you ask for another one (a deep link, or Calculator
  beside Settings) opens at once with no second visit. Windows Terminal is a packaged
  desktop app and opens directly, with no visit at all.

So shell mode loses nothing on the must-have list, but it is not Explorer-free while
Settings or a Store app is open. A user who leaves Settings open all day is running
Explorer all day. That is the price of the apps working, and it is the right
trade-off for an opt-in mode. Normal mode (Explorer hidden by the overlay) stays the default.

### Phase B work list

The probe host is about 1,100 lines. Phase B is roughly the same again, in this
order:

| # | Work | From | Size |
|---|---|---|---|
| 1 | Try starting Explorer on demand for Settings and Store apps, then closing it. If that works, shell mode loses nothing; if not, the opt-in stays as above. **B1: partly; see P13 and item 13** | P8 | spike done |
| 2 | Turn shell mode on and off from the overlay's menu and the installer; uninstall clears the `Shell` value **Done in B3** | spec | small to medium |
| 3 | Draw tray icons in the overlay's bar, pass clicks through, drop icons whose app died. **Done in B2**, including the "+N" overflow menu (its crash was fixed in 951fa19; see B2 checks) | P2 | medium |
| 4 | Notification card: poll the listener, show new toasts, dismiss them; a click opens the app. **Done in B2** | P7 | medium (~300 lines) |
| 5 | Let the volume keys bind without Super or Alt. **Done in B1** | P8 | small |
| 6 | Binds for Win+R (launcher) and Win+E (File Explorer). **Done in B1**; Super+A stays select-all. Quick Settings **done in B2** (the bar's Sound and Power items) | P6, P9 | small |
| 7 | App bars: auto-hide bars, full-screen apps, re-placing after a display change **Done in B3** | P3 | medium |
| 8 | Startup apps: RunOnce `!`/`*` prefixes, no double start when falling back to Explorer or when Windows restarts the host. **Done in B1**; no start delay was needed | P1 | small |
| 9 | Wallpaper: honour `WallpaperStyle`, per-monitor pictures from the overlay's setting **Done in B3** | P4 | small |
| 10 | A font Install action (copy, registry value, `AddFontResourceExW`, `WM_FONTCHANGE`) **Done in B3** | P5 | small |
| 11 | Tests on real hardware: a second monitor, an administrator account, OneDrive signed in, WSL 2 and WSLg | P1, P3, P4, P12 | a test day |
| 12 | Watchdog: count only abnormal overlay exits (a second instance exiting 0 is healthy), treat an overlay already running as healthy, and test whether Windows restarts a dead host. **Done in B1**; Windows did restart it | P0 | small |
| 13 | Explorer on demand for Settings and Store apps: hand the shell window to a started Explorer, then end it and take the shell back **Done in B3** (Explorer stays while the app is open; see B3 checks) | P13 | medium (plan B3) |
| 14 | The overlay cannot start in shell mode while `taskbar-restore.json` holds auto-hide (`1`): the host never reports auto-hide, so recovery always fails, a "Recovery needs attention" box appears (sometimes behind other windows), and the overlay exits. Fix: the host remembers the `ABM_SETSTATE` bit and reports it back, and a recovery error no longer stops start-up. **Done in B2** | B1 review | small |
| 15 | Restart Manager (installers) destroys the host's `Shell_TrayWnd`: after the host answers the close query, the window is gone, so app bars and tray icons have nowhere to go. Likely an outside `WM_CLOSE` reaching `DefWindowProc`; log it, then ignore an outside close. **Done in B2** | B1 review | small |
| 16 | After Windows restarts the host, the overlay re-sends `NIM_ADD` for its tray icon about 15 times and is refused each time; accept a repeated Add as a Modify. **Done in B2** | B1 review | small |
| 17 | On a Restart or an overlay crash, the old overlay puts windows back where they were before tiling (and Explorer flashes its light theme) for about half a second before the new copy tiles them again. In shell mode a Restart could skip that restore. **Done in B2** for a Restart; an overlay crash still restores for about 1.5 seconds | B1 review | small |

Separately, for main and not part of phase B: the overlay's bar does not rebuild
after a live scale-down (P10). It happens with Explorer too.


## B1 final-review fixes, checked in the VM

Both fixes from the final review (commit 1817d51) were tested before and after in the
VM, with screen recordings (attached to the pull request).

- **A slow Restart.** With the overlay's recovery lock held for 9 seconds, the menu's
  Restart. Before: the host saw the old overlay exit 0 with no new one yet, logged
  `(Clean): StartExplorer`, and a stray Explorer ran beside the new overlay
  (`b1-before-slow-restart.mp4`). After: the old overlay exits with code 10
  ("replaced"), the host logs `(Replaced): Adopt` and waits for the new copy; the bar is
  back a second later and no Explorer starts (`b1-after-slow-restart.mp4`,
  `b1-fix-restart-adopted.png`).
- **An installer closing apps.** Restart Manager asked the host to close
  (`RmShutdown`, which then fails with 351 in both builds), then the overlay was killed.
  Before: the host had taken the close query as the session ending, logged
  `(Crashed): Stop`, and left the user with no overlay
  (`b1-before-installer-close.mp4`). After: the query is not treated as a sign-out, the
  host logs `(Crashed): StartOverlay` and the overlay comes back
  (`b1-after-installer-close.mp4`).
- **Whole session.** `shell-mode-tour.mp4`: Super+Enter, Super+E, the launcher, a layout
  change, the volume keys, a Restart (adopted), an overlay kill (restarted by the host)
  and a host kill (restarted by Windows, which adopts the running overlay). File
  Explorer's contents are blurred because the test account's folders have private names.

Testing found work-list items 14 to 17. Item 14 came from the old Restart bug: its stray
Explorer left an auto-hide record that then blocked every overlay start
(`b1-bug-recovery-box.png`) until the file was deleted. Item 15 left the overlay with no
bar after an installer close (`b1-bug-tray-window-gone.png`).

## B2 checks in the VM

Task 8 ran the B2 build in the VM as worktest, in shell mode, on 2026-12-01. Screenshots
are in `evidence/`, recordings are attached to the pull request. The whole session is
`b2-shell-mode-tour.mp4`.

Review Focus:

- **An app quits without removing its icon:** passed. The icon left the bar about 1.9
  seconds after the app was killed (`b2-tray-icons.png`, `b2-shell-mode-tour.mp4`).
- **More icons than fit:** fixed in 951fa19 (failed in the first run). With 15 icons the
  bar shows the first few and a "+N" item (`b2-tray-overflow.png`). Opening that menu
  used to crash the overlay about 2 seconds later with 0xc0000409: the bar opened its
  menus while it still held its own state, and the overlay's 650 ms indicator timer,
  which runs inside the menu's loop, asked for that state again and panicked. The bar's
  right-click menu crashed the same way. The bar now lets go of its state before any
  menu opens. On the fixed build the "+N" menu stayed open 4 seconds, "Tray test 9" got
  `clicked Left`, and the overlay was still the same process 42 seconds later; the bar's
  right-click menu also stayed open without a crash (`b2-fix-overflow-menu.png`).
- **Overlay restart:** passed. After a Restart the icons were back in under a second; the
  only new `NIM_ADD` was the overlay's own icon.
- **Many toasts:** passed. Ten toasts gave a card with the newest three and "+7 more"
  (`b2-notification-card.png`); history was not shown again. A single toast's card
  appeared 1.1 to 1.7 seconds after it was sent and hid after about 6 seconds; × dismisses
  it (`b2-notification-dismiss.png`), and clicking a Notepad toast focused Notepad.
- **An elevated app's icon:** passed, with a deviation. Clicks on a tray icon owned by a
  SYSTEM process reached it and nothing broke, but "click blocked" was never logged:
  shell32 lets the callback through UIPI, so the blocked path is still untested.

Also checked:

- **Tray clicks:** left and right clicks reach the app, including its menu
  (`b2-tray-click.mp4`). A balloon shows as a card (`b2-balloon.png`).
- **Quick Settings** opens from the bar's Sound and Power items (`b2-quick-settings.png`).
  The **notification list** opens from the Clock and from Super+N
  (`b2-notification-list.png`). Under Explorer, the Clock and Super+N open Windows' own
  centre (`b2-explorer-clock-and-super-n.png`).
- **Item 14:** with an auto-hide record in `taskbar-restore.json`, the overlay starts in
  shell mode with no box (`b2-fix-recovery-no-box.png`) and keeps the record; the next
  normal-mode start under Explorer restores auto-hide and removes it.
- **Item 15:** Restart Manager no longer destroys `Shell_TrayWnd`; the host logs
  `tray: WM_CLOSE from outside ignored`, keeps the window, and restarts the killed
  overlay (`b2-fix-tray-window-kept.png`). `RmShutdown` now returns 0 (351 in B1).
- **Item 16:** after a host kill, every re-sent `NIM_ADD` (about 15 from the overlay) is
  accepted and the running overlay is adopted.
- **Item 17:** a Restart with tiled windows, and with the scrolling layout, no longer
  moves them back first (`b2-after-restart-no-flicker.mp4`); the bar is gone for about
  half a second. After several Restarts, Exit puts every window back where it was.
- **A window parked on another workspace across a Restart:** fixed in 310d517 (failed in
  the first run: C came back on workspace 1, `b2-restart-parked-window-returns.png`).
  The old copy put parked windows back on screen before it handed over. It now writes
  `workspace-handoff.json` (the current workspace, the per-monitor workspaces and the
  parked windows), leaves those windows parked, and the new copy reads the file and
  takes them over. Repro on the fixed build: A, B and C tiled, C moved silently to
  workspace 2, then Restart. C stayed off screen at x=-931, workspace 1 held A and B,
  and Super+2 showed C (`b2-fix-restart-parked.png`). Exit then put A, B and C back
  where they first opened. A and B swapped sides after the Restart.
- **Explorer after Exit** (the host still running): Explorer owns `Shell_TrayWnd`, its
  taskbar is set to auto-hide and appears at the bottom edge, Start opens with the
  Windows key, and the tray shows the system icons.

Final-review fixes, checked in the VM as worktest in shell mode on 2026-12-01:

- **The host's own tray list and balloons are still accepted** after the sender check:
  15 test icons showed with a "+13" item, and a left and a right click on an inline icon
  reached the app (`clicked Left`, then `menu opened` and `clicked Right`).
- **A balloon still shows** as a card ("Backup", "Done").
- **Right-click in the "+N" menu:** a right-click on "Tray test 9" opened that app's own
  menu and logged `Tray test 9 clicked Right` (`b2-fix-overflow-right-click.png`). A
  left-click on "Tray test 10" still logged `clicked Left`, and the overlay and host kept
  the same process ids for 30 seconds after.
- **A spoofed tray list is refused:** a script running as worktest sent `WM_COPYDATA`
  with the tray-list type and one fake icon, twice with `wParam` 0 and twice with its
  own window. All four returned 0, the bar's tray did not change
  (`b2-fix-spoof-refused.png`), and the overlay logged one `tray: refused` line per
  sender. Limit: a script that copies the real `Shell_TrayWnd` handle into `wParam` is
  still accepted (it emptied the tray until the host's next list), because
  `WM_COPYDATA` does not say who sent it. The overlay now opens its message filter only
  when it runs elevated, so processes below its integrity level cannot send at all.

Still open:

- **An overlay crash still restores the original placements** for about 1.5 seconds
  before the new copy tiles again (item 17's crash half).
- **The theme flash on Restart** stays, by the Task 2 ruling.
- **Tiled windows can swap sides after a Restart** (seen once, A and B, in the
  parked-window check). Not investigated.
- **`Shell_NotifyIconGetRect` answers a fixed corner**, not the icon's place in the bar.
- **Menu item 20 and bar action 13 do nothing without Explorer.**
- **The balloon's first click** logged nothing once (two of three worked), and
  `BalloonTipShown` is never logged.
- **Small things:** the log writes the em dash in "Omarchy Overlay — paused" as mojibake;
  one log line interleaved during the host kill; "tray: the overlay did not take the icon
  list" is logged after Exit and after a crash; Explorer replays an old toast when it
  starts; the host keeps running beside Explorer after Exit.
- Not run: the "click blocked" path (UIPI did not block), and real hardware (item 11).

## B3 checks in the VM

The B3 builds ran in the VM as worktest, on 2026-12-02 and 2026-12-03, with the stock
theme. Screenshots are in `evidence/`; recordings are kept out of the repo
(`b3-shell-mode-tour.mp4`, `b3-explorer-on-demand.mp4`, `b3-keep-on-top.mp4`,
`b3-host-extras.mp4`, `b3-toggle.mp4`). The whole session is `b3-shell-mode-tour.mp4`
(5 min): shell mode on from the menu, sign out, Settings, Calculator, a full-screen
form, a font install, a per-monitor wallpaper, shell mode off.

Review Focus:

- **Host exe missing after shell mode was turned on:** passed. With the Shell value
  pointing at a file that does not exist, Windows started Explorer and the desktop
  was normal (`b3-probe-missing-host.png`). The README tells the user what to do
  anyway: `RECOVER.cmd`.
- **Explorer never takes or never leaves the shell during a visit:** passed. Closing
  the last Store app handed back in 1.1 to 1.4 s with exactly one host (VM-G, VM-H, VM-I).
  Killing the borrowed Explorer mid-visit gave a new host after 0.16 s (VM-G check 7;
  `b3-after-explorer-killed.png` is from an older build). The orphaned Settings window
  was suspended about 60 s later, as Windows does. Calculator in "Keep on top" mode holds
  the stay too, and handed back 1.2 s after it closed (`b3-calculator-keep-on-top.png`).
- **A File Explorer window open when a visit starts stays open:** passed (VM-G check 6:
  the window and its process were the same after the visit).
- **Startup apps not started twice, tray icons back within about 2 s:** passed. The log
  said "startup: already run in this session" after each handover, and the tray
  programs kept their process IDs. One icon is not back: Windows' own notification
  icon (id 32769, `MoNotificationUx`) is never added again after a handover. That is
  Windows, not the overlay.
- **The overlay elevated:** the menu toggle and the installer refuse or skip the write
  in code and unit tests. It was **not run in the VM**: the test account is a standard
  one and cannot run elevated as itself (`vm-a`, check 8).

Work list items:

- **2, shell mode from the menu and installer:** `b3-toggle-on.png`, `b3-toggle-off.png`,
  `b3-install-shell.png`, `b3-uninstall.png`, `b3-uninstall-recheck.png`, `b3-recover.png`.
  Uninstall under shell mode used to leave `OmarchyShell.exe` in Program Files for good,
  because the running host held it; it is now scheduled for removal at restart
  (`b3-uninstall-recheck.png`).
- **7, app bars:** an auto-hide bar, a full-screen window covering the bar and
  coming back (`b3-full-screen.png`), and a resolution change (`b3-display-change.png`).
- **9, wallpaper:** Fit, Center, Tile and one picture per monitor (`b3-wallpaper-fit.png`,
  `b3-wallpaper-tile.png`, `b3-wallpaper-monitor.png`).
- **10, fonts:** Install > Font copies the file, writes the registry value and the font
  shows in the list (`b3-font-installed.png`, `b3-font-installed-message.png`).
- **13, Explorer on demand:** the shell host and Store apps, above. Earlier
  designs failed in the VM before this one worked: ending Explorer politely killed the
  app (VM-C), ending it hard let Windows suspend the app after 60 s (VM-E, VM-F), and
  a "keep debugging on" workaround crashed the next visit (VM-F). The screenshots
  `b3-settings-empty-frame.png`, `b3-calculator-empty-frame.png` and
  `b3-terminal-class-not-registered.png` show those older failures.

Found along the way:

- **Microsoft Defender can stop `INSTALL.cmd --shell`.** It raised
  `Behavior:Win32/Persistence.A!ml` on the unsigned exe, killed the install, and
  quarantined the file once. The same code under a new hash passed. The cause is the
  write to the per-user Winlogon Shell value, which is what malware does too. Fix:
  restore the exe and run it again. The menu toggle is no way around it: the Admin
  edition's overlay runs as administrator, so the toggle refuses to turn shell mode on.
- **Smart App Control** blocks the unsigned exe outright (see the README).

## Review-fix checks in the VM

The review fixes (a3dbeb0, d7dc5c4, 4a0c59d, 5509b76) ran in the VM as worktest on
2026-12-04, built from 5509b76, with the stock theme. All 14 checks passed. The
Standard edition was unpacked in a test folder. For the Admin edition, worktest was
added to Administrators for the session and installed it elevated through a scheduled
task, because the UAC prompt was not used. No recordings were made. A tray fixture
(one hidden window owning numbered icons, which logs every callback it receives) did
the clicking checks.

Standard edition, in shell mode:

- **1, tray clicks through the host:** passed. Left click: the fixture got 0x201, 0x202
  and 0x400 and its window came to the front. Right click: 0x204, 0x205 and 0x7B, and its
  menu opened (`fix-tray-click.png`). An icon behind the "+N" overflow got its click
  under its own id, and a balloon click arrived as 0x405.
- **2, two GUID icons on one window and id:** passed. Each got its own click, with its
  own callback (0x8101 and 0x8102). Quirk: a GUID icon with the same window and id as a
  plain icon is still taken for that plain icon.
- **3, Settings and a Store app through a visit:** passed. Super+Ctrl+D started
  `visit: begin for ms-settings:display`. Calculator, started from a key during the
  visit, opened directly. The visit ended once both had closed (`ending Explorer`,
  `visit done`). The overlay re-added its tray icon about 17 times at the handback.
- **4, a folder window keeps the visit:** passed. A folder opened inside the visiting
  Explorer (same PID). Explorer stayed when Settings closed and ended in the same second
  that the folder closed. The large-copy case was not run.
- **5, request security:** passed. A medium-integrity WM_COPYDATA with `dwData`
  0x4F4D4531 sent to `Shell_TrayWnd` logged `tray: WM_COPYDATA 1330464049 (40 bytes) not
  handled` and started no visit. A low-integrity process sending OPEN or CLICK to
  `OmarchyShell.Requests` got 0 back, with error 5 (access denied).
- **6, a long notification list:** passed. With 28 balloons the card stays inside the
  work area with "Clear all" visible, and × brings an older one into view
  (`fix-notification-list.png`).
- **7, menu Restart and Exit:** passed. After Restart, the rectangles of all seven tiled
  windows were unchanged (`Replaced): Adopt`). Exit put the windows back where they were
  before tiling and started Explorer (`Clean): StartExplorer`).
- **8, `shell-appbar` suite:** passed twice in a row (5 checks, 0 failures each).
  `shell-appbar smoke` is refused with "run them alone, not with other suites".
- **9, `.exe` inside a folder name:** passed. With the Shell value
  `C:\Tools\OmarchyShell.exe.config\CustomShell.exe`, `--recover` left the value as it
  was (`fix-exe-parsing.png`).

Admin edition, installed with `--install --yes --quiet --user`. The host ran
unelevated and logged `starting overlay through the logon task`; the overlay ran
elevated, started by the task:

- **10, clicks on elevated icons:** passed. The elevated fixture got its left and right
  clicks, and the elevated overlay's own icon opened its menu
  (`fix-admin-tray-click.png`). No `click blocked` line was logged: a medium host's tray
  callbacks reach elevated apps.
- **11, a forged icon list:** passed. A non-elevated process sent an OMT1 list naming
  another process's window with callback 0x10, using wParam = `Shell_TrayWnd`. The
  overlay accepted the list and drew a blank icon, but clicking it logged `click: no icon
  window=0x1042a id=77 callback=0x10; ignored` and nothing reached the window.
- **12, overlay crashes:** passed. The first kill gave `Crashed): StartOverlay` and the
  new copy came from the logon task, elevated. A second kill 44 s later gave
  `Crashed): StartExplorer`. A restart brought shell mode back.
- **13, shell mode after Restart and Exit:** passed. The overlay restarted during a
  visit logged `Shell mode: on`. After menu Exit, a copy started by hand runs as a
  normal overlay: it reads Explorer's tray (`Tray lookup:` is logged), which shell mode
  never does. One misleading line: after Exit, the old copy's watchdog logs `Shell mode:
  on`. It decides while the host still holds its mutex (`recovery::watchdog` calls
  `shell_mode()`), so in the log the line appears to belong to the new copy.
- **14, uninstall in shell mode, then reinstall:** passed. The uninstall cleared the
  Shell value, renamed the running host to `OmarchyShell.exe.install-old`, and queued
  that file and the folder for deletion at restart. A reinstall before the restart, then
  setting the Shell value again, put `OmarchyShell.exe` back. After the restart the file
  was there and shell mode started through the logon task. Windows skipped the queued
  folder delete because the folder was not empty. A plain uninstall followed by a
  restart removed the folder.

## Not in this plan

Still open after B3:

- **`ABM_SETSTATE` and `ABM_GETTASKBARPOS`.** There is no taskbar to describe. B2 already
  stopped the overlay depending on them.
- **Hiding Explorer's taskbar while it stays for an app.** Explorer's own taskbar
  shows during a stay (the test account's was auto-hidden). Hiding it as normal mode
  does is a follow-up; revisit if it is jarring.
- **Clearing the Shell value for every account on uninstall.** Only accounts that are
  signed in are cleared, and the missing-host check shows a stale value only costs a
  fallback to Explorer.
- **A real second monitor and an administrator account:** item 11, a test day on real
  hardware. This includes running the elevated installer and menu toggle for real.
- **Toast actions, `Shell_NotifyIconGetRect`, Win+D and Win+X:** as listed in B2.
- **A time limit on a stay.** A Store app process that lingers after its window
  closes keeps Explorer up, and so does one the host cannot see.

Small things a user could notice:

- The "Shell mode is on" message after `INSTALL.cmd --shell` can open behind other
  windows.
- Toggle > Shell mode shows no on/off state.
- After a resolution change with a full-screen window up, the bar can be drawn over
  that window until the next window change.
- Calculator opened beside Settings opens behind it, and the focus can stay on File
  Explorer after a visit.
- A launch is lost with no message if the borrowed Explorer dies before the app opens.
- The Windows Security tray icon is missing from the bar during a stay, and the
  overlay re-adds its own icon about 14 times at each handback.
- `--install --quiet --shell` exits 0 even when shell mode is refused.
- Switching between modes can leave wallpaper restore records from the other mode.
- The first launcher open of a session shows typed text about 2 s late.
- A lone Settings deep link (`ms-settings:`) gives the host no process to watch, so it
  relies on the window.

## Notes

- `shell_vm.py signin` turns on automatic sign-in for worktest (HKLM Winlogon
  `AutoAdminLogon`, `ForceAutoLogon`, `DefaultUserName`), then restarts the VM.
  Signing the current user out from the guest agent did not work: `quser` prints
  nothing there. `ForceAutoLogon` also signs worktest straight back in after a sign-out.
- The VM's own Matt account no longer signs in at boot while automatic sign-in is set
  to worktest.

## Later ideas (recorded, not planned)

- **File manager:** File Explorer stays the default (P9, Super+E). Matt's own file
  explorer, inode (Windows and Linux), is available as an alternative if File Explorer
  ever falls short.
- **Omarchy apps through WSL:** after B2 and B3, a future test: run Omarchy in WSL so
  the shell can open real Omarchy apps, only the ones that work well on Windows. It
  needs WSL 2 and WSLg, so it runs on real hardware (P12: WSL 2 doesn't start in this
  VM), likely together with item 11's test day.
