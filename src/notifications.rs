//! Shell mode's notifications: Windows' toast history, polled once a second, because the
//! listener's change event does not reach an app without package identity. The overlay
//! shows the new toasts in its own card (`notification_card.rs`), as Explorer is gone.
use crate::tray_list::{Balloon, TrayEntry};
use std::collections::HashSet;

/// Where a card row came from, which decides what its × and its click do.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A toast in Windows' history, by its ID.
    Toast(u32),
    /// A tray balloon, kept in memory only, with the icon that sent it.
    Balloon(TrayEntry),
}

/// One card row: a toast from Windows' notification history or a tray balloon.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows build reads toasts
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub source: Source,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
}

/// The IDs in `current` that earlier polls did not see, in `current`'s order. The first
/// poll (`seen` is None) only records the history, so it is never shown as new.
pub fn fresh(seen: &mut Option<HashSet<u32>>, current: &[u32]) -> Vec<u32> {
    let new = match seen {
        Some(known) => current.iter().copied().filter(|id| !known.contains(id)).collect(),
        None => vec![],
    };
    // Only what is still there is kept, so dismissed IDs are forgotten.
    *seen = Some(current.iter().copied().collect());
    new
}

/// Rows of toasts a card of new toasts shows; the rest are counted as "+N more".
#[cfg_attr(not(windows), allow(dead_code))]
pub const CARD_ROWS: usize = 3;

/// For `new` toasts on a card of at most `max` rows: (rows shown, the "+N more" count).
pub fn card_rows(new: usize, max: usize) -> (usize, usize) {
    (new.min(max), new.saturating_sub(max))
}

/// Adds `new` toasts (newest first, `new_more` beyond them) to a card already showing
/// `shown` and `shown_more`, so a burst split across polls keeps its whole count:
/// (the newest `max` toasts, the "+N more" count).
pub fn merge_card(shown: &[Toast], shown_more: usize, new: &[Toast], new_more: usize, max: usize) -> (Vec<Toast>, usize) {
    let all: Vec<Toast> = new.iter().chain(shown).cloned().collect();
    let (rows, extra) = card_rows(all.len(), max);
    (all[..rows].to_vec(), shown_more + new_more + extra)
}

/// Balloons kept for the notification list; older ones are dropped.
#[cfg_attr(not(windows), allow(dead_code))]
pub const MAX_BALLOONS: usize = 20;

/// The card row for a balloon: the icon's tip (first line) names the app.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn balloon_toast(balloon: Balloon) -> Toast {
    let app = balloon.entry.tip.lines().next().unwrap_or_default().to_string();
    Toast { source: Source::Balloon(balloon.entry), app, aumid: String::new(), title: balloon.title, body: balloon.text }
}

/// Puts `new` first in `list` (newest first) and keeps the newest `MAX_BALLOONS`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn push_balloon(list: &mut Vec<Toast>, new: Toast) {
    list.insert(0, new);
    list.truncate(MAX_BALLOONS);
}

/// Removes the first row equal to `gone` from `list`; true when one was there.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn drop_balloon(list: &mut Vec<Toast>, gone: &Toast) -> bool {
    list.iter().position(|row| row == gone).map(|at| list.remove(at)).is_some()
}

/// True when the row's ID is the one a toast has; used by the listener to track history.
fn toast_id(toast: &Toast) -> Option<u32> {
    match toast.source {
        Source::Toast(id) => Some(id),
        Source::Balloon(_) => None,
    }
}

/// True when the AUMID's last `.`, `!` or `\` segment, without `.exe`, is the exe stem.
pub fn aumid_matches(aumid: &str, exe_stem: &str) -> bool {
    let aumid = aumid.to_lowercase();
    let aumid = aumid.strip_suffix(".exe").unwrap_or(&aumid);
    let last = aumid.rsplit(['.', '!', '\\']).next().unwrap_or_default();
    !last.is_empty() && last == exe_stem.to_lowercase()
}

#[cfg(windows)]
pub use listener::{start, Request, Update};

#[cfg(windows)]
mod listener {
    use super::{fresh, Toast};
    use std::{
        sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        time::Duration,
    };
    use windows::{
        core::{Result, HSTRING},
        UI::Notifications::{
            KnownNotificationBindings,
            Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
            NotificationKinds, UserNotification,
        },
        Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    };

    pub enum Update {
        /// Toasts that arrived since the last poll, newest first.
        New(Vec<Toast>),
        /// The whole history, newest first, after a poll that changed it.
        All(Vec<Toast>),
        /// The user has not let apps read notifications; polling has stopped.
        Denied,
    }
    pub enum Request {
        /// Send `All` again after the next poll.
        List,
        Remove(u32),
        ClearAll,
    }

    /// Starts the polling thread. It stops when either end of the channel is dropped.
    pub fn start() -> (Receiver<Update>, Sender<Request>) {
        let (updates, received) = channel();
        let (requests, asked) = channel();
        std::thread::spawn(move || unsafe {
            // WinRT's blocking `.get()` needs the multithreaded apartment.
            let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(error) = run(&updates, &asked) {
                crate::windows::log(&format!("Notifications: the listener stopped ({}).", error.message()));
            }
            if started {
                CoUninitialize();
            }
        });
        (received, requests)
    }

    fn run(updates: &Sender<Update>, requests: &Receiver<Request>) -> Result<()> {
        use UserNotificationListenerAccessStatus as Access;
        let listener = UserNotificationListener::Current()?;
        // A failed request counts as a refusal, as the user can only fix either in Settings.
        if listener.GetAccessStatus()? != Access::Allowed
            && listener.RequestAccessAsync().and_then(|asked| asked.get()).ok() != Some(Access::Allowed)
        {
            let _ = updates.send(Update::Denied);
            return Ok(());
        }
        let generic = KnownNotificationBindings::ToastGeneric()?;
        let mut seen = None;
        let mut last: Vec<Toast> = vec![];
        let mut resend = false;
        let mut failing = false;
        loop {
            match read(&listener, &generic) {
                Ok(all) => {
                    failing = false;
                    let ids: Vec<u32> = all.iter().filter_map(super::toast_id).collect();
                    let new: Vec<Toast> = fresh(&mut seen, &ids)
                        .into_iter()
                        .filter_map(|id| all.iter().find(|t| super::toast_id(t) == Some(id)).cloned())
                        .collect();
                    if (resend || all != last) && updates.send(Update::All(all.clone())).is_err() {
                        return Ok(());
                    }
                    if !new.is_empty() && updates.send(Update::New(new)).is_err() {
                        return Ok(());
                    }
                    last = all;
                    resend = false;
                }
                // Logged once, not every second, while it keeps failing.
                Err(error) if !failing => {
                    failing = true;
                    crate::windows::log(&format!("Notifications: could not read them ({}).", error.message()));
                }
                Err(_) => {}
            }
            // A request (a click on the card) cuts the wait short, so the next poll shows it.
            let request = match requests.recv_timeout(Duration::from_secs(1)) {
                Ok(request) => request,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            let done = match request {
                Request::List => {
                    resend = true;
                    Ok(())
                }
                Request::Remove(id) => listener.RemoveNotification(id),
                Request::ClearAll => listener.ClearNotifications(),
            };
            if let Err(error) = done {
                crate::windows::log(&format!("Notifications: Windows refused the change ({}).", error.message()));
            }
        }
    }

    /// The toast history, newest first. A toast that cannot be read is left out.
    fn read(listener: &UserNotificationListener, generic: &HSTRING) -> Result<Vec<Toast>> {
        let mut found: Vec<(i64, Toast)> = listener
            .GetNotificationsAsync(NotificationKinds::Toast)?
            .get()?
            .into_iter()
            .filter_map(|n| Some((n.CreationTime().ok()?.UniversalTime, toast(&n, generic).ok()?)))
            .collect();
        found.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        Ok(found.into_iter().map(|(_, toast)| toast).collect())
    }

    fn toast(notification: &UserNotification, generic: &HSTRING) -> Result<Toast> {
        let info = notification.AppInfo()?;
        let aumid = info.AppUserModelId()?.to_string();
        let app = info
            .DisplayInfo()
            .and_then(|d| d.DisplayName())
            .map(|name| name.to_string())
            .unwrap_or_else(|_| aumid.clone());
        // The first text is the title, the rest the body; a toast without texts keeps both empty.
        let texts: Vec<String> = notification
            .Notification()
            .and_then(|n| n.Visual())
            .and_then(|v| v.GetBinding(generic))
            .and_then(|b| b.GetTextElements())
            .map(|elements| elements.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string()).collect())
            .unwrap_or_default();
        let (title, body) = texts.split_first().map(|(t, rest)| (t.clone(), rest.join("\n"))).unwrap_or_default();
        Ok(Toast { source: super::Source::Toast(notification.Id()?), app, aumid, title, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn toasts(ids: std::ops::Range<u32>) -> Vec<Toast> {
        // Newest first, as the listener sends them.
        ids.rev().map(|id| Toast { source: Source::Toast(id), app: String::new(), aumid: String::new(), title: String::new(), body: String::new() }).collect()
    }
    fn ids(toasts: &[Toast]) -> Vec<u32> {
        toasts.iter().filter_map(toast_id).collect()
    }
    #[test]
    fn a_burst_split_across_two_polls_counts_every_toast() {
        let first = toasts(1..7);
        let (rows, more) = card_rows(first.len(), 3);
        let (shown, shown_more) = merge_card(&[], 0, &first[..rows], more, 3);
        assert_eq!((ids(&shown), shown_more), (vec![6, 5, 4], 3));
        let second = toasts(7..11);
        let (rows, more) = card_rows(second.len(), 3);
        let (shown, shown_more) = merge_card(&shown, shown_more, &second[..rows], more, 3);
        assert_eq!((ids(&shown), shown_more), (vec![10, 9, 8], 7));
    }
    #[test]
    fn a_burst_after_the_card_hid_starts_fresh() {
        let (shown, more) = merge_card(&[], 0, &toasts(1..3), 0, 3);
        assert_eq!((ids(&shown), more), (vec![2, 1], 0));
    }
    #[test]
    fn merged_rows_are_newest_first() {
        let (shown, more) = merge_card(&toasts(1..3), 0, &toasts(3..4), 0, 3);
        assert_eq!((ids(&shown), more), (vec![3, 2, 1], 0));
    }
    fn balloon(id: u32, tip: &str) -> Balloon {
        let entry = TrayEntry { window: 1, id, callback: 2, version: 4, icon: 0, tip: tip.into() };
        Balloon { entry, title: "Backup".into(), text: "Done".into() }
    }
    #[test]
    fn a_balloon_row_is_named_by_the_tip() {
        let row = balloon_toast(balloon(7, "Backup tool\nidle"));
        assert_eq!((row.app.as_str(), row.title.as_str(), row.body.as_str()), ("Backup tool", "Backup", "Done"));
        assert!(matches!(row.source, Source::Balloon(ref entry) if entry.id == 7));
    }
    #[test]
    fn only_the_newest_twenty_balloons_are_kept() {
        let mut list = vec![];
        for id in 0..25 {
            push_balloon(&mut list, balloon_toast(balloon(id, "x")));
        }
        assert_eq!(list.len(), MAX_BALLOONS);
        assert!(matches!(&list[0].source, Source::Balloon(entry) if entry.id == 24));
        assert!(matches!(&list[19].source, Source::Balloon(entry) if entry.id == 5));
    }
    #[test]
    fn dismissing_a_balloon_drops_only_that_one() {
        let mut list = vec![];
        for tip in ["a", "b"] {
            push_balloon(&mut list, balloon_toast(balloon(7, tip)));
        }
        let gone = list[1].clone();
        assert!(drop_balloon(&mut list, &gone));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].app, "b");
        assert!(!drop_balloon(&mut list, &gone));
    }
    #[test]
    fn aumid_matching() {
        assert!(aumid_matches("Microsoft.Windows.Notepad", "notepad"));
        assert!(aumid_matches(r"C:\Tools\backup.exe", "Backup"));
        assert!(!aumid_matches("Contoso.Mail", "notepad"));
    }
}
