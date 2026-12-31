//! Lets only one copy of the app run for each user.
//!
//! macOS already does it when the same bundle is opened twice, and tells the
//! running app. It does not when there are two bundles, with `open -n`, or when
//! the binary runs from a terminal.
//!
//! The first copy holds a lock on a file. The lock belongs to the process and
//! not to the file, so it goes away with a crash too, and nobody has to erase
//! anything. Another copy knocks on a socket and leaves.

use std::{
    fs::{self, File, TryLockError},
    io,
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    thread,
    time::Duration,
};

const LOCK: &str = "running.lock";
const SOCKET: &str = "running.sock";

/// The right to run. Keep it for as long as the app does.
///
/// Whatever goes wrong with the files, the app still opens: a second copy is a
/// smaller problem than no copy at all.
#[derive(Debug, Default)]
pub struct OnlyCopy {
    /// `None` when other copies cannot be stopped.
    _lock: Option<File>,
    /// `None` when other copies cannot tell that they were opened.
    knocks: Option<UnixListener>,
}

/// `None` when another copy is running. By then it already knows about this one.
pub fn claim() -> Option<OnlyCopy> {
    let Some(home) = std::env::home_dir() else {
        log::error!("no home folder, so another copy of Talkmeter could run too");
        return Some(OnlyCopy::default());
    };
    claim_in(&home.join("Library/Application Support/Talkmeter"))
}

fn claim_in(folder: &Path) -> Option<OnlyCopy> {
    let socket = folder.join(SOCKET);
    let lock = match lock(folder) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            // It fails while the other copy is still starting, and then its
            // window is about to appear anyway.
            let _ = UnixStream::connect(socket);
            return None;
        }
        Err(error) => {
            log::error!("another copy of Talkmeter could run too: {error}");
            return Some(OnlyCopy::default());
        }
    };
    let knocks = listen(&socket)
        .inspect_err(|error| {
            log::error!("other copies of Talkmeter will leave in silence: {error}")
        })
        .ok();
    Some(OnlyCopy {
        _lock: Some(lock),
        knocks,
    })
}

/// `None` when another process has the lock.
fn lock(folder: &Path) -> io::Result<Option<File>> {
    fs::create_dir_all(folder)?;
    let file = File::create(folder.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Only for who has the lock: it takes the place of a socket left behind.
fn listen(socket: &Path) -> io::Result<UnixListener> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => UnixListener::bind(socket),
    }
}

impl OnlyCopy {
    /// Calls `tell`, on another thread, each time another copy is opened.
    pub fn on_opened_again(&mut self, tell: impl Fn() + Send + 'static) {
        let Some(knocks) = self.knocks.take() else {
            return;
        };
        thread::spawn(move || {
            loop {
                match knocks.accept() {
                    Ok(_) => tell(),
                    Err(error) => {
                        log::warn!("could not hear another copy of Talkmeter: {error}");
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        path::PathBuf,
        process::{Child, Command, Stdio},
        sync::mpsc,
    };

    use super::*;
    use crate::logs;

    const FOLDER: &str = "TALKMETER_TEST_ONLY_COPY";

    /// A temporary folder for each test, erased at the end. The real one is
    /// never touched.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // Short, because the path of a socket has a limit of 104 bytes.
            Self(std::env::temp_dir().join(format!("tm-{name}-{}", std::process::id())))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Ends the other process even when the test fails.
    struct Killed(Child);

    impl Killed {
        fn kill(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Killed {
        fn drop(&mut self) {
            self.kill();
        }
    }

    #[test]
    fn a_second_copy_leaves_and_the_first_one_knows() {
        let folder = Folder::new("two");
        let mut first = claim_in(&folder.0).expect("nothing is running");
        let (sender, opened) = mpsc::channel();
        first.on_opened_again(move || sender.send(()).unwrap());
        for _ in 0..2 {
            assert!(claim_in(&folder.0).is_none());
            opened
                .recv_timeout(Duration::from_secs(10))
                .expect("the first copy hears each one");
        }
    }

    #[test]
    fn a_copy_that_was_killed_stops_nobody() {
        let folder = Folder::new("killed");
        let mut other = Killed(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--ignored", "--nocapture"])
                .arg("app::only_copy::tests::a_copy_for_another_test_to_kill")
                .env(FOLDER, &folder.0)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let output = BufReader::new(other.0.stdout.take().unwrap());
        assert!(
            output
                .lines()
                .any(|line| line.unwrap().contains("it is running")),
            "the other copy started"
        );
        assert!(claim_in(&folder.0).is_none());

        other.kill();
        assert!(folder.0.join(LOCK).exists(), "it cleaned nothing up");
        assert!(folder.0.join(SOCKET).exists(), "it cleaned nothing up");
        let next = claim_in(&folder.0).expect("the lock went away with it");
        assert!(next.knocks.is_some(), "it hears the copies after it");
    }

    #[test]
    #[ignore = "a_copy_that_was_killed_stops_nobody starts it"]
    fn a_copy_for_another_test_to_kill() {
        let Some(folder) = std::env::var_os(FOLDER) else {
            return;
        };
        let _copy = claim_in(Path::new(&folder)).expect("nothing is running");
        println!("it is running");
        thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn the_app_opens_even_when_the_folder_cannot_be_created() {
        logs::capture();
        let folder = Folder::new("file");
        fs::create_dir_all(&folder.0).unwrap();
        let file = folder.0.join("a-file");
        fs::write(&file, "").unwrap();

        let mut copy = claim_in(&file.join("Talkmeter")).expect("the app opens");
        copy.on_opened_again(|| {});
        assert!(copy._lock.is_none());
        assert!(logs::captured().contains("another copy of Talkmeter could run too"));
    }

    #[test]
    fn a_socket_that_fails_does_not_cost_the_lock() {
        logs::capture();
        let folder = Folder::new("socket");
        // A folder with that name cannot be replaced by a socket.
        fs::create_dir_all(folder.0.join(SOCKET)).unwrap();
        let first = claim_in(&folder.0).expect("the app opens");
        assert!(first.knocks.is_none());
        assert!(claim_in(&folder.0).is_none(), "the second one still leaves");
        assert!(logs::captured().contains("other copies of Talkmeter will leave in silence"));
    }
}
