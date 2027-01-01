//! When the overlay exits, decide whether to start it again, wait on a copy that replaced
//! it, or give the desktop back to Explorer. Pure, so the rule is tested on Linux.

/// Two crashes within this many seconds mean the overlay cannot stay up: fall back.
const WINDOW: u64 = 60;

/// How the overlay the host was waiting on ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Non-zero exit code, or the code could not be read.
    Crashed,
    /// Exit code 0 and no other copy running: the user chose Exit.
    Clean,
    /// Another copy is running, as after the menu's Restart.
    Replaced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    StartOverlay,
    /// Wait on the copy that is already running.
    Adopt,
    StartExplorer,
    /// The session is ending: start nothing.
    Stop,
}

/// The overlay's exit code after the menu's Restart started a new copy: `RESTART_EXIT_CODE`
/// in src/command_run.rs.
pub const RESTARTING: i32 = 10;

/// How long to look for another copy's window after the overlay exits with `code`. A new
/// copy waits for the recovery lock and its watchdog before it opens its window, so a
/// Restart gets longer than an Exit; a crash looks once, so the restart stays quick.
pub fn wait_for_copy(code: Option<i32>) -> std::time::Duration {
    std::time::Duration::from_secs(match code {
        Some(RESTARTING) => 20,
        Some(0) => 5,
        _ => 0,
    })
}

/// Whether a `WM_QUERYENDSESSION` with this `lParam` ends the session. `ENDSESSION_CLOSEAPP`
/// (0x1) is an installer's Restart Manager asking one app to close: the session goes on.
pub fn session_ending(lparam: isize) -> bool {
    lparam & 0x1 == 0
}

pub fn exit_kind(code: Option<i32>, other_running: bool) -> Exit {
    match (code, other_running) {
        (_, true) => Exit::Replaced,
        (Some(0), false) => Exit::Clean,
        _ => Exit::Crashed,
    }
}

/// `failures` holds the times (seconds) of earlier crashes; a crash adds `now` to it.
pub fn after_exit(exit: Exit, ending: bool, failures: &mut Vec<u64>, now: u64) -> Action {
    if ending {
        return Action::Stop;
    }
    match exit {
        Exit::Replaced => Action::Adopt,
        Exit::Clean => Action::StartExplorer,
        Exit::Crashed => {
            failures.push(now);
            decide(failures, now)
        }
    }
}

fn decide(failures: &[u64], now: u64) -> Action {
    let recent = failures.iter().filter(|&&t| now.saturating_sub(t) <= WINDOW).count();
    if recent >= 2 {
        Action::StartExplorer
    } else {
        Action::StartOverlay
    }
}

/// Whether the overlay in `folder` is the installed Admin edition, which must be started through
/// its elevated logon task: the folder is `%ProgramFiles%\OmarchyOverlay` (`install_dir` in
/// src/install.rs; the install does not copy the `edition-admin` marker).
pub fn starts_through_task(folder: &std::path::Path, program_files: &std::path::Path) -> bool {
    // Built as text so the Windows separator is used on every build host.
    let installed = format!("{}\\OmarchyOverlay", program_files.display());
    folder.to_string_lossy().eq_ignore_ascii_case(&installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_installed_admin_folder_starts_through_the_task() {
        use std::path::Path;
        let program_files = Path::new(r"C:\Program Files");
        assert!(starts_through_task(Path::new(r"C:\Program Files\OmarchyOverlay"), program_files));
        assert!(starts_through_task(Path::new(r"c:\program files\omarchyoverlay"), program_files));
        assert!(!starts_through_task(Path::new(r"C:\Tools\OmarchyOverlay"), program_files), "a Standard copy");
        assert!(!starts_through_task(Path::new(r"C:\Program Files\Other"), program_files));
    }

    #[test]
    fn first_start_starts_the_overlay() {
        assert_eq!(decide(&[], 0), Action::StartOverlay);
    }

    #[test]
    fn a_crash_restarts() {
        let mut f = vec![];
        assert_eq!(after_exit(Exit::Crashed, false, &mut f, 100), Action::StartOverlay);
        assert_eq!(f, vec![100]);
    }

    #[test]
    fn two_crashes_within_a_minute_fall_back() {
        let mut f = vec![100];
        assert_eq!(after_exit(Exit::Crashed, false, &mut f, 150), Action::StartExplorer);
    }

    #[test]
    fn crashes_far_apart_keep_restarting() {
        let mut f = vec![100];
        assert_eq!(after_exit(Exit::Crashed, false, &mut f, 400), Action::StartOverlay);
    }

    #[test]
    fn a_restart_from_the_menu_is_adopted_not_counted() {
        let mut f = vec![100];
        assert_eq!(after_exit(Exit::Replaced, false, &mut f, 110), Action::Adopt);
        assert_eq!(f, vec![100]);
    }

    #[test]
    fn exit_from_the_menu_hands_over_to_explorer() {
        assert_eq!(after_exit(Exit::Clean, false, &mut vec![], 0), Action::StartExplorer);
    }

    #[test]
    fn nothing_starts_while_the_session_ends() {
        assert_eq!(after_exit(Exit::Crashed, true, &mut vec![], 0), Action::Stop);
        assert_eq!(after_exit(Exit::Clean, true, &mut vec![], 0), Action::Stop);
    }

    #[test]
    fn a_restart_gives_the_new_copy_longer_to_appear() {
        // The new copy waits on the recovery lock and its watchdog before it opens a window.
        assert_eq!(wait_for_copy(Some(RESTARTING)), std::time::Duration::from_secs(20));
        assert_eq!(wait_for_copy(Some(0)), std::time::Duration::from_secs(5));
        assert_eq!(wait_for_copy(Some(101)), std::time::Duration::ZERO);
        assert_eq!(wait_for_copy(None), std::time::Duration::ZERO);
        assert_eq!(exit_kind(Some(RESTARTING), true), Exit::Replaced);
        assert_eq!(exit_kind(Some(RESTARTING), false), Exit::Crashed);
    }

    #[test]
    fn an_installer_closing_the_host_is_not_a_sign_out() {
        assert!(session_ending(0)); // shut down or restart
        assert!(session_ending(0x8000_0000)); // ENDSESSION_LOGOFF
        assert!(!session_ending(0x1)); // ENDSESSION_CLOSEAPP: Restart Manager asks one app to close
    }

    #[test]
    fn exit_kinds() {
        assert_eq!(exit_kind(Some(0), true), Exit::Replaced);
        assert_eq!(exit_kind(Some(0), false), Exit::Clean);
        assert_eq!(exit_kind(Some(-1), false), Exit::Crashed);
        assert_eq!(exit_kind(None, false), Exit::Crashed);
    }
}
