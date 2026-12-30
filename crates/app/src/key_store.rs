//! Keeps the key of the relay in the password store of the system: the Credential Manager of
//! Windows, the keychain of macOS, or what has the Secret Service on Linux.

#[cfg_attr(windows, path = "key_store/windows.rs")]
#[cfg_attr(target_os = "macos", path = "key_store/macos.rs")]
#[cfg_attr(target_os = "linux", path = "key_store/linux.rs")]
mod system;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

/// What the system shows as the name of the entry
const NAME: &str = if cfg!(feature = "script") {
    "DDNet Map Editor test"
} else {
    "DDNet Map Editor"
};
const ACCOUNT: &str = "Relay key";

enum Task {
    Load,
    Save(String),
    Forget,
}

/// The system can ask the user something before it answers, so another thread waits for it. That
/// one does everything in order.
#[derive(Default)]
pub struct KeyStore {
    thread: Option<(Sender<Task>, Receiver<Answer>)>,
    was_loaded: bool,
}

pub enum Answer {
    Key(String),
    Problem(String),
}

fn run(task: Task) -> Option<Answer> {
    let problem = |what: &str, e: String| Some(Answer::Problem(format!("{what}: {e}")));
    match task {
        Task::Load => match system::load(NAME, ACCOUNT) {
            Ok(key) => key.map(Answer::Key),
            Err(e) => problem("Could not load the relay key", e),
        },
        Task::Save(key) => match system::save(NAME, ACCOUNT, &key) {
            Ok(()) => None,
            Err(e) => problem("Could not save the relay key", e),
        },
        Task::Forget => match system::forget(NAME, ACCOUNT) {
            Ok(()) => None,
            Err(e) => problem("Could not delete the relay key", e),
        },
    }
}

impl KeyStore {
    fn start(&mut self, task: Task, wake: impl Fn() + Send + 'static) {
        let (tasks, _) = self.thread.get_or_insert_with(|| {
            let ((tasks, todo), (done, answers)) = (channel(), channel());
            thread::spawn(move || {
                for answer in todo.into_iter().filter_map(run) {
                    if done.send(answer).is_err() {
                        return;
                    }
                    wake();
                }
            });
            (tasks, answers)
        });
        // It only ends with the editor.
        let _ = tasks.send(task);
    }

    /// Asks for the key, but only once.
    pub fn load(&mut self, wake: impl Fn() + Send + 'static) {
        if !std::mem::replace(&mut self.was_loaded, true) {
            self.start(Task::Load, wake);
        }
    }

    pub fn save(&mut self, key: &str, wake: impl Fn() + Send + 'static) {
        self.start(Task::Save(key.to_owned()), wake);
    }

    pub fn forget(&mut self, wake: impl Fn() + Send + 'static) {
        self.start(Task::Forget, wake);
    }

    pub fn answer(&self) -> Option<Answer> {
        self.thread.as_ref()?.1.try_recv().ok()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::system::{forget, load, save};

    #[test]
    fn a_key_is_kept_until_it_is_forgotten() {
        let name = format!("DDNet Map Editor unit test {}", std::process::id());
        let key = || load(&name, "Relay key").unwrap();
        assert_eq!(key(), None);
        for new in ["first", "zweiter schlüssel"] {
            save(&name, "Relay key", new).unwrap();
            assert_eq!(key().as_deref(), Some(new));
        }
        forget(&name, "Relay key").unwrap();
        assert_eq!(key(), None);
        forget(&name, "Relay key").unwrap();
    }
}
