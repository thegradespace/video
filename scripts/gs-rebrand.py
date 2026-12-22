#!/usr/bin/env python3
"""Turn upstream's product names into ours in the strings people see.

  python3 scripts/gs-rebrand.py            rewrite the Rust sources in place (safe to run again)
  python3 scripts/gs-rebrand.py --check    list what is left; exit 1 if anything is

Run it again after every merge of an upstream release: new upstream strings arrive carrying
upstream's names. Only string literals are touched. Left alone on purpose:

- comments, and identifiers such as crate names and FILMCRAFT_* environment variables (they are
  not shown to anyone);
- translation keys, the literal inside tl!(...) and tlf!(...): the English text is the key the
  catalogs (crates/ui-egui/src/i18n/*.tsv) are looked up by, and the i18n tests read those
  literals from the source, so they stay as upstream wrote them. They are renamed when they are
  shown instead (crates/ui-egui/src/brand.rs, called from i18n), and a key this script did
  rename (a menu label, a settings note) is looked up under upstream's spelling
  (`brand::upstream_key`);
- byte strings (b"..."): they are markers written into files, part of the format;
- sample text in the tests of crates that show nothing to people (SKIP_CRATES below);
- names joined to other letters, such as "FilmCraftGenerator" in OTIO metadata or the
  "ArtCraftLauncher" folder, which are identifiers other programs match;
- a line marked `brand-ok:` with its reason (names kept in saved files and settings so that
  projects made by either program still open in the other), and the statement of origin and
  copyright notices, which upstream's licence requires to stay as they are.
"""
import pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
RENAMES = [
    (re.compile(r"\bFilmCraft Nightly\b"), "Gradespace Video Nightly"),
    (re.compile(r"\bArtCraft Launcher\b"), "Gradespace Suite"),
    (re.compile(r"\bFilmCraft\b"), "Gradespace Video"),
    (re.compile(r"\bArtCraft\b"), "Gradespace"),
]
UPSTREAM = re.compile(r"\b(FilmCraft|ArtCraft)\b")
# One token at a time over the whole file, so that a string running over several lines is one string:
# a comment, a character, a raw string, or a string.
TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|'(?:[^'\\\n]|\\.)'|r(#*)"(?:.*?)"\1|"(?:[^"\\]|\\.)*["]""", re.S)
# What precedes a literal when it is a translation key.
I18N_CALL = re.compile(r"(?:\btl!|\btlf!)\s*\(\s*$")
KEEP = ("based on FilmCraft by the ArtCraft team", "Copyright (c)", "Copyright ©")
SKIP_FILES = {
    "crates/ui-egui/src/brand.rs",
}
# Crates whose tests use the name as sample text, or that show nothing to people under the
# product's name.
SKIP_CRATES = ("crates/testkit/", "crates/golden/")

def process(path, check):
    text = path.read_text(encoding="utf-8")
    if not UPSTREAM.search(text):
        return []
    left = []

    def swap(m):
        lit = m.group(0)
        if lit.startswith(("//", "/*", "'")) or not UPSTREAM.search(lit) or any(k in lit for k in KEEP):
            return lit
        # Byte strings (b"..", br#".."#) are written into files: part of the format.
        if m.start() > 0 and text[m.start() - 1] in "bB" and (m.start() < 2 or not (text[m.start() - 2].isalnum() or text[m.start() - 2] == "_")):
            return lit
        line_start = text.rfind("\n", 0, m.start()) + 1
        line_end = text.find("\n", m.start())
        if "brand-ok:" in text[line_start : line_end if line_end >= 0 else len(text)]:
            return lit
        if I18N_CALL.search(text[max(0, m.start() - 200) : m.start()]):
            return lit
        new = lit
        for pattern, ours in RENAMES:
            new = pattern.sub(ours, new)
        if new != lit:
            left.append((text.count("\n", 0, m.start()) + 1, lit))
        return new

    new_text = TOKEN.sub(swap, text)
    if new_text != text and not check:
        path.write_text(new_text, encoding="utf-8")
    return left

def main():
    check = "--check" in sys.argv
    total = 0
    for top in ("crates", "apps"):
        for path in sorted((ROOT / top).rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            if rel in SKIP_FILES or "/target/" in rel or rel.startswith(SKIP_CRATES):
                continue
            for number, lit in process(path, check):
                total += 1
                if check:
                    print(f"{rel}:{number}: {' '.join(lit.split())[:140]}")
    print(f"{'left to rename' if check else 'renamed'}: {total} string(s)")
    return 1 if check and total else 0

sys.exit(main())
