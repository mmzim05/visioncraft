//! A native folder picker that leaves the window alive while it is open.
//!
//! The dialog comes from the desktop (through the XDG portal), so it looks like every other
//! dialog on the user's system. It blocks, so it runs on its own thread and the window asks for the
//! answer each frame.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;

/// Opens the system's folder dialog and hands back the folder the user chose.
#[derive(Default)]
pub struct FolderPicker {
    waiting: Option<Receiver<Option<PathBuf>>>,
}

impl FolderPicker {
    /// Whether a dialog is open now.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Opens the dialog, starting in `start` when that folder exists. Does nothing while one is
    /// already open.
    pub fn open(&mut self, ctx: &egui::Context, title: &str, start: &Path) {
        if self.busy() {
            return;
        }
        let (send, receive) = mpsc::channel();
        let (ctx, title, start) = (ctx.clone(), title.to_owned(), start.to_owned());
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if start.is_dir() {
                dialog = dialog.set_directory(start);
            }
            // The picker may be gone by the time the user answers, and nobody then waits.
            let _ = send.send(dialog.pick_folder());
            ctx.request_repaint();
        });
        self.waiting = Some(receive);
    }

    /// The folder the user chose, once, if the dialog was answered since the last call. Cancelling
    /// the dialog, or no desktop to show it on, gives nothing.
    pub fn take(&mut self) -> Option<PathBuf> {
        let receiver = self.waiting.as_ref()?;
        match receiver.try_recv() {
            Ok(answer) => {
                self.waiting = None;
                answer
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.waiting = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_given_once_and_frees_the_picker() {
        let (send, receive) = mpsc::channel();
        let mut picker = FolderPicker {
            waiting: Some(receive),
        };
        assert!(picker.busy());
        assert_eq!(picker.take(), None, "no answer yet");
        assert!(picker.busy());
        assert!(send.send(Some(PathBuf::from("/pictures"))).is_ok());
        assert_eq!(picker.take(), Some(PathBuf::from("/pictures")));
        assert!(!picker.busy());
        assert_eq!(picker.take(), None);
    }

    #[test]
    fn a_cancelled_dialog_and_a_dialog_that_died_both_give_nothing() {
        let (send, receive) = mpsc::channel();
        let mut picker = FolderPicker {
            waiting: Some(receive),
        };
        assert!(send.send(None).is_ok());
        assert_eq!(picker.take(), None);
        assert!(!picker.busy());

        let (send, receive) = mpsc::channel::<Option<PathBuf>>();
        let mut picker = FolderPicker {
            waiting: Some(receive),
        };
        drop(send);
        assert_eq!(picker.take(), None);
        assert!(
            !picker.busy(),
            "a thread that died must not leave the picker stuck"
        );
    }
}
