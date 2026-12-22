#!/usr/bin/env python3
"""Give the Windows installer and the Linux packages Gradespace's names and ids.

Upstream's packaging names the product, its maker, its links, its Windows upgrade
identity and its app id. A fork must not ship under any of those: the Windows
upgrade code in particular would make our installer replace upstream's program.

Run again after merging an upstream release:

    python3 scripts/gs-packaging.py          # change files
    python3 scripts/gs-packaging.py --check  # only report what is left

It renames files that carry the app id, then rewrites text. The program files keep
their names (filmcraft, filmcraft-cli), as on the Mac. The Mac bundle
(packaging/macos/Info.plist.in, package.sh) is kept by hand.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

OLD_ID = "ai.storyteller.filmcraft"
NEW_ID = "com.gradespace.video"
OLD_UPGRADE = "31E6FB14-9DBC-41DD-B24B-26B71FB31B62"
# Made once for Gradespace Video. Never change it after a release: Windows uses it to find
# the copy to update. Not upstream's and not another Gradespace app's.
NEW_UPGRADE = "F270C78A-45C1-42CC-895D-F66A0039E9FE"
SOURCE = "https://github.com/thegradespace/video"

# Applied to every tracked text file: the app id is one identity across code and packaging.
# Not the Nightly channel's id (ai.storyteller.filmcraft.nightly): upstream's shared library derives
# it from the app's machine name for its launcher, and this fork ships no Nightly.
OLD_ID_RE = re.compile(r"ai\.storyteller\.filmcraft(?!\.nightly|\\\.nightly)")
EVERYWHERE = [
    ('developer id="ai.storyteller"', 'developer id="com.gradespace"'),
]

# Applied only under packaging/windows and packaging/linux, in this order.
PACKAGING = [
    # The App Paths component: our own GUID, made once. Windows counts a component's users by GUID
    # across every installed product, so sharing upstream's would let one uninstall break the
    # other. Never change it after a release.
    ("15933017-925B-4963-8992-52000EB26AAA", "03E1C4CD-37C4-4226-B44A-9CCC987A75D6"),
    (OLD_UPGRADE, NEW_UPGRADE),
    ("Learning Machines LLC", "Gradespace Ltd"),
    ("https://getartcraft.com/apps/filmcraft", SOURCE),
    ("https://discord.gg/artcraft", SOURCE + "/issues"),
    ("https://raw.githubusercontent.com/storytold/filmcraft/", "https://raw.githubusercontent.com/thegradespace/video/"),
    ("https://github.com/storytold/filmcraft", SOURCE),
    ("ghcr.io/storytold/filmcraft", "ghcr.io/thegradespace/video"),
    ("storytold/filmcraft", "thegradespace/video"),
    ("${GITHUB_ACTOR:-storytold}", "${GITHUB_ACTOR:-thegradespace}"),
    ("FilmCraft maintainers <filmcraft@storyteller.ai>", "Gradespace Video maintainers <support@thegradespace.com>"),
    ("<filmcraft@storyteller.ai>", "<support@thegradespace.com>"),
    # The Flatpak may read the suite launcher's shared data folder; ours has no launcher yet, and
    # the folder is named after the suite.
    ("xdg-data/ArtCraft/versions", "xdg-data/Gradespace/versions"),
    ("ArtCraft Launcher", "Gradespace Suite"),
    ("FilmCraft Nightly", "Gradespace Video Nightly"),
]
# File-type ids must be one word. The registry key is the product's name as written, spaces and
# all: upstream's installer check looks for "Software\<name>".
PACKAGING_RE = [
    (re.compile(r"(Software\\+)GradespaceVideo\b(?!\.)"), r"\1Gradespace Video"),
    (re.compile(r"\bFilmCraft\.(?=[A-Z])"), "GradespaceVideo."),
    (re.compile(r"\bFilmCraft\b"), "Gradespace Video"),
    (re.compile(r"\bArtCraft\b"), "Gradespace"),
    # The name has a space now: a shell assignment needs quotes, and "FilmCraft video editor" reads
    # badly once the name ends in "Video".
    (re.compile(r"^(\s*product)=Gradespace Video$", re.M), r"\1='Gradespace Video'"),
    (re.compile(r"Gradespace Video( Nightly)? video editor"), r"Gradespace Video\1, a video editor"),
    # "Gradespace" is longer than eight letters, so the installer stores the folder as
    # "short|long". Upstream's check compared the whole field, which only worked for "ArtCraft".
    (re.compile(r"(\$\w+\['CraftSuiteFolder'\]\[1\]) -ne 'Gradespace'"), r"(\1 -split '\\|')[-1] -ne 'Gradespace'"),
]

PACKAGING_DIRS = ("packaging/windows/", "packaging/linux/")
# storytold/craft-* are upstream's own libraries, which we still fetch from them.
# The Nightly id is upstream's library's.
LEFT = re.compile(r"FilmCraft|ArtCraft|artcraft|storytold(?!/craft-)|Learning Machines|ai\.storyteller(?!\.filmcraft\.nightly)|storyteller\.ai|" + OLD_UPGRADE)


def tracked() -> list[str]:
    out = subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [line for line in out.splitlines() if line]


def rename_files(check: bool) -> int:
    count = 0
    for name in tracked():
        if OLD_ID not in name:
            continue
        count += 1
        if not check:
            subprocess.run(["git", "mv", name, name.replace(OLD_ID, NEW_ID)], cwd=ROOT, check=True)
    return count


def rewrite(name: str, text: str) -> str:
    text = OLD_ID_RE.sub(NEW_ID, text)
    for old, new in EVERYWHERE:
        text = text.replace(old, new)
    if name.startswith(PACKAGING_DIRS):
        for old, new in PACKAGING:
            text = text.replace(old, new)
        for pattern, new in PACKAGING_RE:
            text = pattern.sub(new, text)
    return text


def main() -> int:
    check = "--check" in sys.argv
    renamed = rename_files(check)
    changed = 0
    left: list[str] = []
    me = "scripts/gs-packaging.py"
    for name in tracked():
        path = ROOT / name
        if name == me or not path.is_file():
            continue
        try:
            raw = path.read_bytes()
            text = raw.decode("utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        new = rewrite(name, text)
        if new != text:
            changed += 1
            if not check:
                # Keep the file's own line endings (some Windows scripts use CRLF).
                path.write_bytes(new.encode("utf-8"))
        if name.startswith(PACKAGING_DIRS):
            for number, line in enumerate(new.splitlines(), 1):
                if LEFT.search(line):
                    left.append(f"{name}:{number}: {line.strip()[:140]}")
    verb = "would change" if check else "changed"
    print(f"{verb}: {changed} file(s); files to rename: {renamed}; upstream names left in Windows and Linux packaging: {len(left)}")
    for line in left:
        print("  " + line)
    return 1 if (check and (changed or renamed)) else 0


if __name__ == "__main__":
    sys.exit(main())
