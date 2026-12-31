//! Starting and saving projects from the chat. Plain requests are understood here, without Claude:
//! they cost nothing, need no key, and work before there is a film to ask about.

/// What to do with the project itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectAsk {
    /// Start a new one. Otherwise it is about the open one.
    pub start: bool,
    pub save: bool,
    pub name: Option<String>,
}

impl ProjectAsk {
    /// How it is written in an answer: `new`, `save` or `new_and_save`.
    pub(crate) fn of(what: &str, name: &str) -> Option<Self> {
        let (start, save) = match what {
            "new" => (true, false),
            "save" => (false, true),
            "new_and_save" => (true, true),
            _ => return None,
        };
        Some(Self { start, save, name: file_name(name) })
    }
}

/// `name` as a file can be called, or none.
fn file_name(name: &str) -> Option<String> {
    let name = name.trim().trim_matches(['"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}']);
    let name = name.strip_suffix(".fcproj").unwrap_or(name);
    let name: String = name.chars().filter(|c| !c.is_control()).map(|c| if matches!(c, '/' | '\\' | ':') { '-' } else { c }).take(80).collect();
    let name = name.trim().trim_start_matches('.').to_owned();
    (!name.is_empty()).then_some(name)
}

const BEFORE: [&str; 13] =
    ["can you", "could you", "would you", "i want to", "i would like to", "i'd like to", "let's", "lets", "please", "now", "then", "ok", "okay"];
const AFTER: [&str; 4] = ["please", "for me", "now", "thanks"];
const AND_SAVE: [&str; 8] =
    ["and save", "and save it", "and save this", "and save that", "and then save it", "then save it", "and save the project", "and save the new project"];

/// `words` without `phrase` at the front.
fn front<'a, 'b>(words: &'a [&'b str], phrase: &str) -> Option<&'a [&'b str]> {
    let n = phrase.split(' ').count();
    let same = words.len() >= n && words.iter().zip(phrase.split(' ')).all(|(w, p)| w.trim_end_matches(',').replace('\u{2019}', "'").eq_ignore_ascii_case(p));
    same.then(|| words.get(n..)).flatten()
}

/// `words` without `phrase` at the end.
fn back<'a, 'b>(words: &'a [&'b str], phrase: &str) -> Option<&'a [&'b str]> {
    let at = words.len().checked_sub(phrase.split(' ').count())?;
    let (kept, end) = words.split_at_checked(at)?;
    front(end, phrase).map(|_| kept)
}

fn first<'a, 'b>(words: &'a [&'b str], phrases: &[&str]) -> Option<&'a [&'b str]> {
    phrases.iter().find_map(|p| front(words, p))
}

/// The name after "called". One that may be more than a name is left to Claude, unless `alone`.
fn named(words: &[&str], leads: &[&str], alone: bool) -> Option<Option<String>> {
    if words.is_empty() {
        return Some(None);
    }
    let name = first(words, leads)?.join(" ");
    let quoted = name.starts_with(['"', '\u{201c}']) && name.ends_with(['"', '\u{201d}']);
    // "as an mp4" is the film, not the project
    let film = ["mp4", "mov", "gif", "prores", "hevc", "mp3", "wav", "video", "movie"];
    if name.split_whitespace().any(|w| film.iter().any(|f| w.eq_ignore_ascii_case(f))) {
        return None;
    }
    if !quoted && !alone && (name.contains([',', ';', '\n']) || name.contains(". ") || name.contains(" and ")) {
        return None;
    }
    file_name(&name).map(Some)
}

/// What `text` asks to do with the project, if that is all it asks. `alone`: there is no film, so
/// Claude cannot be asked, and more is taken as a request for a new project.
pub fn plainly(text: &str, alone: bool) -> Option<ProjectAsk> {
    let all: Vec<&str> = text.trim().trim_end_matches(['.', '!', '?']).split_whitespace().collect();
    let mut words = all.as_slice();
    while let Some(rest) = first(words, &BEFORE) {
        words = rest;
    }
    while let Some(rest) = AFTER.iter().find_map(|p| back(words, p)) {
        words = rest;
    }
    if let Some(rest) = front(words, "save") {
        if rest.is_empty() {
            return Some(ProjectAsk { save: true, ..ProjectAsk::default() });
        }
        let rest = first(rest, &["the project", "this project", "my project", "the current project", "project"])?;
        let name = named(rest, &["as", "called", "named", "with the name"], alone)?;
        return Some(ProjectAsk { start: false, save: true, name });
    }
    let begun = first(words, &["start", "create", "make", "begin", "set up"]);
    let mut rest = begun.or_else(|| front(words, "open")).unwrap_or(words);
    rest = first(rest, &["me a", "me", "an", "a", "the"]).unwrap_or(rest);
    let mut new = false;
    while let Some(r) = first(rest, &["brand new", "new", "blank", "empty", "fresh", "another"]) {
        (rest, new) = (r, true);
    }
    let rest = front(rest, "project").filter(|_| new || begun.is_some())?;
    let short = AND_SAVE.iter().find_map(|p| back(rest, p));
    let save = short.is_some() || (alone && rest.iter().any(|w| w.eq_ignore_ascii_case("save")));
    let name = named(short.unwrap_or(rest), &["called", "named", "with the name", "and call it", "and name it"], alone);
    let name = if alone { name.flatten() } else { name? };
    Some(ProjectAsk { start: true, save, name })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(start: bool, save: bool, name: Option<&str>) -> Option<ProjectAsk> {
        Some(ProjectAsk { start, save, name: name.map(str::to_owned) })
    }

    #[test]
    fn plain_requests_need_no_claude() {
        let is = |text: &str, want: Option<ProjectAsk>| assert_eq!(plainly(text, false), want, "{text}");
        is("Save", ask(false, true, None));
        is("please save the project.", ask(false, true, None));
        is("Save my project as Garden day", ask(false, true, Some("Garden day")));
        is("Start a new project", ask(true, false, None));
        is("Can you start a new project and save it?", ask(true, true, None));
        is("Create a project called \"Mum and Dad\" and save it, please", ask(true, true, Some("Mum and Dad")));
        is("New project named Garden/2026", ask(true, false, Some("Garden-2026")));
        is("Let\u{2019}s open a blank project", ask(true, false, None));
        for other in [
            "Save it as an mp4",
            "save the film",
            "Save the project as an mp4",
            "Open a project",
            "Open the project",
            "Add a title that says new project",
            "Start a new project with these clips",
            "Make a project video",
            "Start a new project called Garden and add captions",
            "Save the project, then cut the pauses",
            "",
        ] {
            is(other, None);
        }
    }

    #[test]
    fn with_no_film_more_is_a_new_project() {
        assert_eq!(plainly("Start a new project for my garden film and save it", true), ask(true, true, None));
        assert_eq!(plainly("Cut the pauses", true), None);
    }
}
