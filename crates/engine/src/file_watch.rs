//! Noticing what happens to the open project's file outside this app (desktop hosts only):
//! another program saving it, deleting it or moving it.
//!
//! The file is looked at about once a second. Save then asks before it writes over somebody
//! else's version ([`Session::save_question`]), and Auto Save's "also save the current project"
//! leaves such a file alone. Unlike Write, Sheets and Slides the file isn't locked: a project is
//! small, is often kept in a synced folder, and its media can't be held that way.
//!
//! Nothing happens until the host calls [`Session::enable_file_watch`]: headless sessions, tests
//! and the browser are unaffected.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use web_time::{Instant, SystemTime};

use crate::{EngineError, Result, Session};

/// How often the project's file is looked at.
pub const POLL: Duration = Duration::from_secs(1);

/// How a file looked when it was read or saved here: enough to tell that another program wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

/// The [`FileStamp`] of the file at `path`, `None` when there is none (or it can't be looked at).
#[cfg(not(target_arch = "wasm32"))]
pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file).map(|m| FileStamp { len: m.len(), modified: m.modified().ok() })
}

/// The browser has no files to look at.
#[cfg(target_arch = "wasm32")]
pub fn file_stamp(_path: &Path) -> Option<FileStamp> {
    None
}

/// What is known of the open project's file.
#[derive(Clone, Debug, Default)]
pub struct FileWatch {
    enabled: bool,
    /// How the file looked when it was read or saved here. `None`: the project has no file, or
    /// there was none to look at.
    pub(crate) disk: Option<FileStamp>,
    /// How it looked at the last poll, when that wasn't `disk`: two polls that agree make a
    /// change, so a file being written now isn't reported half way.
    seen: Option<Option<FileStamp>>,
    changed: bool,
    missing: bool,
    /// When the copy this project was brought back from was written (unix seconds), until it is saved.
    pub(crate) recovered: Option<i64>,
    last_poll: Option<Instant>,
}

impl FileWatch {
    /// The project was just read from, or written to, a file that looked like `disk`.
    pub(crate) fn settled(&mut self, disk: Option<FileStamp>) {
        *self = Self { enabled: self.enabled, disk, last_poll: self.last_poll, ..Self::default() };
    }

    /// One look at the file: whether it has just gone.
    fn look(&mut self, now: Option<FileStamp>) -> bool {
        let Some(disk) = self.disk else { return false };
        if now == Some(disk) {
            (self.seen, self.changed, self.missing) = (None, false, false);
            return false;
        }
        if self.seen.replace(now) != Some(now) {
            return false;
        }
        let gone = now.is_none() && !self.missing;
        (self.missing, self.changed) = (now.is_none(), now.is_some());
        gone
    }
}

/// A path beside `path` with `stem` for its name, or `stem 2`, `stem 3`… when that is taken.
fn free_name(path: &Path, stem: &str) -> Option<PathBuf> {
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (1..1000)
        .map(|n| path.with_file_name(if n == 1 { format!("{stem}{ext}") } else { format!("{stem} {n}{ext}") }))
        .find(|p| std::fs::symlink_metadata(p).is_err())
}

impl Session {
    /// Starts watching the open project's file. Desktop hosts call it once at start.
    pub fn enable_file_watch(&mut self) {
        self.file_watch.enabled = true;
    }

    /// Looks at the project's file once a [`POLL`]. Called with the background work of each frame.
    /// A project whose file has gone counts as unsaved, so closing or quitting asks about it.
    pub(crate) fn poll_file(&mut self) {
        if !self.file_watch.enabled || self.file_watch.last_poll.is_some_and(|t| t.elapsed() < POLL) {
            return;
        }
        self.file_watch.last_poll = Some(Instant::now());
        let Some(path) = self.path.as_deref() else { return };
        let now = file_stamp(Path::new(path));
        if self.file_watch.look(now) {
            // The file it was saved to is no longer there.
            self.saved_revision = 0;
        }
    }

    /// How soon the host should come back to look again, while there is a file to watch.
    pub fn file_watch_wait(&self) -> Option<Duration> {
        (self.file_watch.enabled && self.path.is_some()).then_some(POLL)
    }

    /// Whether the project's file was deleted or moved while it was open.
    pub fn file_missing(&self) -> bool {
        self.file_watch.missing
    }

    /// Whether another program wrote the project's file since it was read or saved here.
    pub fn file_changed(&self) -> bool {
        self.file_watch.changed
    }

    /// When the project's file was last written (unix seconds), by its own record.
    pub fn file_modified(&self) -> Option<i64> {
        let at = file_stamp(Path::new(self.path.as_deref()?))?.modified?;
        i64::try_from(at.duration_since(web_time::UNIX_EPOCH).ok()?.as_secs()).ok()
    }

    /// When the copy this project was brought back from was written (unix seconds), until it is saved.
    pub fn recovered_at(&self) -> Option<i64> {
        self.file_watch.recovered
    }

    /// Whether Save has to ask before it writes over the project's own file: another program has
    /// written it since. Looks at the file now, not as the last poll saw it.
    pub(crate) fn save_question(&mut self, path: &str) -> Option<&'static str> {
        if !self.file_watch.enabled || self.path.as_deref() != Some(path) {
            return None;
        }
        let now = file_stamp(Path::new(path))?;
        if self.file_watch.disk.is_none_or(|disk| disk == now) {
            return None;
        }
        self.file_watch.changed = true;
        Some("fileChanged")
    }
}

/// `file.settleChange`: another program wrote the project's file. `mine` saves over it; `both`
/// saves this project beside it under a new name; `theirs` opens the file as it is now, keeping
/// unsaved changes in a file of their own first.
pub(crate) fn settle_change(s: &mut Session, keep: Option<&str>) -> Result<Value> {
    let bad = |m: &str| EngineError::Other(format!("file.settleChange: {m}"));
    let path = s.path.clone().ok_or_else(|| bad("the project has no file yet"))?;
    let file = Path::new(&path);
    let own = format!("{} (my version)", file.file_stem().unwrap_or_default().to_string_lossy());
    let free = || free_name(file, &own).map(|p| p.to_string_lossy().into_owned()).ok_or_else(|| bad("no free name was found for a copy"));
    match keep {
        Some("mine") => s.execute("file.save", json!({"overwrite": true})),
        Some("both") => {
            let to = free()?;
            s.execute("file.saveAs", json!({"path": to}))
        }
        Some("theirs") => {
            let mine = if s.is_dirty() {
                let to = free()?;
                s.execute("file.saveCopy", json!({"path": to}))?;
                Some(to)
            } else {
                None
            };
            s.execute("file.open", json!({"path": path}))?;
            Ok(json!({"path": path, "mine": mine}))
        }
        _ => Err(bad("`keep` is \"mine\", \"theirs\" or \"both\"")),
    }
}
