//! The key that makes Chief's local model answer Chief and nobody else.
//!
//! Listening on loopback keeps the network out. It does not keep out this
//! machine: any program on it can reach the port, and so can a page open in a
//! browser, because `llama-server` answers requests from every origin. A page
//! could have the model work for it, and read what it wrote back. So the server
//! is started with a key and refuses whoever does not send it.
//!
//! **One key per installation rather than one per launch.** An engine orphaned
//! by a crash is still holding a few gigabytes when Chief is next opened, and
//! Chief uses it rather than starting a second beside it. With a new key each
//! time it would be locked out of its own server until the machine restarted.
//!
//! It is kept in a file only its owner may read, which is what protects the
//! database beside it, and handed to the server in the environment rather than
//! on the command line, where every account on the machine could read it. A
//! program running as this user can still find it; such a program can read the
//! database too.

use std::io::Write;
use std::path::Path;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;

/// Where the key is kept, in the app's data directory.
const FILE: &str = "engine.key";

/// The variable `llama-server` reads its key from.
pub const VARIABLE: &str = "LLAMA_API_KEY";

/// How many random bytes the key is made of.
const LENGTH: usize = 32;

/// A key for the local servers.
///
/// `Debug` is written by hand so that printing whatever holds one does not
/// print it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl std::fmt::Debug for Key {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Key(hidden)")
    }
}

impl Key {
    /// This installation's key, made the first time it is asked for.
    ///
    /// A key that cannot be saved is still used: the servers are locked for this
    /// run, and the next one makes another.
    #[must_use]
    pub fn load_or_create(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE);

        if let Some(kept) = read(&path) {
            return kept;
        }

        let key = Self::generate();
        if let Err(error) = write(&path, &key) {
            eprintln!("the local model's key could not be saved: {error}");
        }

        key
    }

    pub(crate) fn generate() -> Self {
        let mut bytes = [0_u8; LENGTH];
        getrandom::fill(&mut bytes).expect("the operating system should provide randomness");

        Self(URL_SAFE_NO_PAD.encode(bytes))
    }

    /// The key itself, for the two places that have to send it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// The saved key, if there is one and it is whole. A file cut short by a full
/// disk would otherwise lock the server with something guessable.
fn read(path: &Path) -> Option<Key> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;

    (bytes.len() == LENGTH).then(|| Key(text.to_string()))
}

fn write(path: &Path, key: &Key) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // Removed first so the mode below applies: it is only read when a file is
    // created, and what is there may be a broken one anybody could read.
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    options.open(path)?.write_all(key.expose().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A directory that does not exist yet, as on a first launch.
    fn scratch(name: &str) -> Scratch {
        let root = std::env::temp_dir().join(format!("chief-key-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        Scratch(root)
    }

    #[test]
    fn the_next_launch_can_still_talk_to_an_engine_a_crash_left_behind() {
        let dir = scratch("kept");

        assert_eq!(Key::load_or_create(&dir.0), Key::load_or_create(&dir.0));
    }

    #[test]
    fn no_two_installations_share_a_key() {
        let (one, other) = (scratch("one"), scratch("other"));

        assert_ne!(Key::load_or_create(&one.0), Key::load_or_create(&other.0));
    }

    #[test]
    fn a_broken_file_is_replaced_rather_than_used() {
        let dir = scratch("broken");
        std::fs::create_dir_all(&dir.0).expect("should create the directory");

        for broken in ["", "abc", "not a key at all"] {
            std::fs::write(dir.0.join(FILE), broken).expect("should write");

            let key = Key::load_or_create(&dir.0);

            assert_ne!(key.expose(), broken);
            assert_eq!(key, Key::load_or_create(&dir.0), "{broken:?} was kept");
        }
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_the_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = scratch("mode");
        std::fs::create_dir_all(&dir.0).expect("should create the directory");
        // A broken one, readable by all, must not lend its mode to the new one.
        std::fs::write(dir.0.join(FILE), "abc").expect("should write");

        let _ = Key::load_or_create(&dir.0);

        let mode = std::fs::metadata(dir.0.join(FILE))
            .expect("should have been written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn printing_one_does_not_print_it() {
        let key = Key::generate();

        assert!(!format!("{key:?}").contains(key.expose()));
    }
}
