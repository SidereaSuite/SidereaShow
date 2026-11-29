//! Keyboard focus after full screen (SIDSHOW-15). On macOS the window takes the keyboard focus away from the web view when it
//! leaves full screen: the animation ends after the last resize the frontend could react to, and from then on every key press is
//! dead until a click. The frontend cannot know when the animation is over, so the shell does: it watches the resizes of the main
//! window and gives the web view the focus back once they have been quiet for a moment. It is done here and not in the page so
//! that no window capability is needed, and it also covers the plain "Exit Full Screen" of the system.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager, WindowEvent};

/// How long the main window has to stay without a resize before the web view gets the focus.
const QUIET: Duration = Duration::from_millis(200);

/// Counts resize events and says when they have stopped. At most one waiter runs at a time, however many events come.
#[derive(Default)]
struct Quiet(Mutex<QuietState>);

#[derive(Default)]
struct QuietState {
    events: u64,
    waiting: bool,
}

impl Quiet {
    fn state(&self) -> MutexGuard<'_, QuietState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A resize happened. True when the caller has to start a waiter, false when one is running already.
    fn touch(&self) -> bool {
        let mut state = self.state();
        state.events += 1;
        !std::mem::replace(&mut state.waiting, true)
    }

    /// The number of events so far.
    fn events(&self) -> u64 {
        self.state().events
    }

    /// Whether no event has come since `seen`; then the waiter is done, otherwise it waits again.
    fn finish_if_unchanged(&self, seen: u64) -> bool {
        let mut state = self.state();
        let quiet = state.events == seen;
        if quiet {
            state.waiting = false;
        }
        quiet
    }
}

/// Gives the web view of the main window the focus back whenever a burst of resizes (the end of the full-screen animation) is over.
/// A window that is not the focused one is left alone, so another app that has the focus keeps it.
pub fn keep_web_view_focused(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let quiet = Arc::new(Quiet::default());
    let focused = window.clone();
    window.on_window_event(move |event| {
        if !matches!(event, WindowEvent::Resized(_)) || !quiet.touch() {
            return;
        }
        let quiet = Arc::clone(&quiet);
        let focused = focused.clone();
        thread::spawn(move || {
            loop {
                let seen = quiet.events();
                thread::sleep(QUIET);
                if quiet.finish_if_unchanged(seen) {
                    break;
                }
            }
            if focused.is_focused().unwrap_or(false) {
                let webview: &tauri::Webview = focused.as_ref();
                let _ = webview.set_focus();
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_event_starts_a_waiter_and_the_following_ones_do_not() {
        let quiet = Quiet::default();
        assert!(quiet.touch());
        assert!(!quiet.touch());
        assert!(!quiet.touch());
    }

    #[test]
    fn the_waiter_keeps_waiting_while_events_arrive() {
        let quiet = Quiet::default();
        quiet.touch();
        let seen = quiet.events();
        quiet.touch();
        assert!(!quiet.finish_if_unchanged(seen));
        assert!(quiet.finish_if_unchanged(quiet.events()));
    }

    #[test]
    fn a_finished_waiter_makes_room_for_the_next_burst() {
        let quiet = Quiet::default();
        quiet.touch();
        assert!(quiet.finish_if_unchanged(quiet.events()));
        assert!(quiet.touch());
    }

    #[test]
    fn an_event_between_the_last_check_and_the_end_is_not_lost() {
        let quiet = Quiet::default();
        quiet.touch();
        let seen = quiet.events();
        // The event comes while the waiter is about to finish: it cannot finish on the old count, and no second waiter starts.
        assert!(!quiet.touch());
        assert!(!quiet.finish_if_unchanged(seen));
    }
}
