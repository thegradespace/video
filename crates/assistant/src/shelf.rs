//! The person's skills on disk: a folder each, holding `SKILL.md` and the files it uses.

use std::path::{Path, PathBuf};

use crate::skill::{MOST_WORDS, Skill};

const NOTES: &str = "SKILL.md";
/// Largest file kept with a skill: an opening or a song, not a film.
const MOST_BYTES: u64 = 500_000_000;

/// A skill of the person's own and the folder it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub skill: Skill,
    pub folder: PathBuf,
}

impl Kept {
    /// Where its files are.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.skill.files.iter().map(|f| self.folder.join(f)).collect()
    }
}

/// Every skill in `shelf`, by name. A folder that cannot be read is left out.
pub fn list(shelf: &Path) -> Vec<Kept> {
    let folders = std::fs::read_dir(shelf).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    let mut all: Vec<Kept> = folders.filter_map(|f| open(&f)).collect();
    all.sort_by_key(|k| k.skill.name.to_lowercase());
    all
}

fn open(folder: &Path) -> Option<Kept> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let mut skill = read_file(&folder.join(NOTES), &name).ok()?;
    let files = std::fs::read_dir(folder).ok()?.flatten().filter(|e| e.path().is_file());
    skill.files = files.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|f| f != NOTES && !f.starts_with('.')).collect();
    skill.files.sort();
    Some(Kept { skill, folder: folder.to_owned() })
}

fn read_file(path: &Path, name: &str) -> Result<Skill, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("The file could not be opened: {e}"))?.len();
    if size > MOST_WORDS as u64 * 5 {
        return Err("The file is too long for a skill.".into());
    }
    let text = std::fs::read_to_string(path).map_err(|_| "The file is not a text file.".to_owned())?;
    Skill::read(&text, name).map_err(str::to_owned)
}

/// Read a skill someone wrote, to look at before it is kept. A `SKILL.md` goes by its folder's name
/// when it has none of its own.
pub fn read(path: &Path) -> Result<Skill, String> {
    let named = if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(NOTES)) { path.parent().and_then(Path::file_name) } else { path.file_stem() };
    read_file(path, &named.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// A folder name that every system takes.
fn folder_name(name: &str) -> String {
    let plain: String = name.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '-' }).take(60).collect();
    let plain = plain.trim().to_owned();
    // names Windows keeps for itself
    let taken = ["con", "prn", "aux", "nul"].contains(&plain.to_lowercase().as_str());
    if plain.chars().all(|c| !c.is_alphanumeric()) || taken { format!("Skill {plain}").trim().to_owned() } else { plain }
}

/// Keep `skill` in `shelf`: in `was`, the folder it was opened from, or in a new one. `add` are
/// files to copy in; a file of the folder that `skill.files` no longer names is taken out.
pub fn save(shelf: &Path, was: Option<&Path>, skill: &Skill, add: &[PathBuf]) -> Result<Kept, String> {
    if let Some(why) = skill.trouble() {
        return Err(why.into());
    }
    let wrong = |e: std::io::Error| format!("The skill could not be saved: {e}");
    let folder = match was {
        // only a folder of the shelf is ever written to
        Some(f) if f.parent() == Some(shelf) => f.to_owned(),
        _ => {
            let name = folder_name(&skill.name);
            let free = |n: &String| !shelf.join(n).exists();
            let name = std::iter::once(name.clone()).chain((2..1000).map(|i| format!("{name} {i}"))).find(free).ok_or("The skill could not be saved.")?;
            shelf.join(name)
        }
    };
    for f in add {
        let size = std::fs::metadata(f).map_err(wrong)?.len();
        if size > MOST_BYTES {
            return Err(format!("{} is too large to keep with a skill.", f.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    std::fs::create_dir_all(&folder).map_err(wrong)?;
    if let Some(old) = open(&folder) {
        for gone in old.skill.files.iter().filter(|f| !skill.files.contains(f)) {
            std::fs::remove_file(folder.join(gone)).map_err(wrong)?;
        }
    }
    for f in add {
        let to = folder.join(f.file_name().ok_or("The skill could not be saved.")?);
        if *f != to {
            std::fs::copy(f, to).map_err(wrong)?;
        }
    }
    // a full disk must not leave half a skill in place of a whole one
    let half = folder.join(".SKILL.md.new");
    std::fs::write(&half, skill.write()).and_then(|()| std::fs::rename(&half, folder.join(NOTES))).map_err(wrong)?;
    open(&folder).ok_or_else(|| "The skill could not be read again after saving.".into())
}

/// Take a skill off the shelf. Only a folder of `shelf` that holds a skill is removed.
pub fn remove(shelf: &Path, kept: &Kept) -> Result<(), String> {
    if kept.folder.parent() != Some(shelf) || !kept.folder.join(NOTES).is_file() {
        return Err("The skill is no longer there.".into());
    }
    std::fs::remove_dir_all(&kept.folder).map_err(|e| format!("The skill could not be deleted: {e}"))
}
