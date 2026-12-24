#!/usr/bin/env python3
"""Builds Gradespace Video's interface icons (crates/ui-egui/src/icon_art.rs) in one style: soft duotone.

Most icons are Phosphor Icons duotone (MIT, https://phosphoricons.com), with the soft fill raised from 20 % to 30 %
so it reads on dark panels. Editing icons Phosphor has nothing for (split, trims, slip, ...) are our own drawings on
the same 256 grid: 16-unit strokes with round caps and joins, and the same 30 % fill. Every icon draws in one ink.

    python3 scripts/gs-ui-icons.py PHOSPHOR_CORE_DIR

PHOSPHOR_CORE_DIR is an unpacked @phosphor-icons/core 2.1.1 package. Writes the Rust table and icons/MAPPING.md.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ART = ROOT / "crates/ui-egui/src/icon_art.rs"
MAPPING = ROOT / "crates/ui-egui/icons/MAPPING.md"

# `Icon` variant -> Phosphor duotone name.
PHOSPHOR = {
    "Selection": "cursor", "RateStretch": "gauge", "Remix": "shuffle", "Razor": "knife", "Pen": "pen-nib",
    "Rectangle": "rectangle", "Ellipse": "circle", "Hand": "hand", "Zoom": "magnifying-glass-plus", "Type": "text-t",
    "Play": "play", "Pause": "pause", "StepBack": "caret-left", "StepFwd": "caret-right",
    "GoToIn": "arrow-line-left", "GoToOut": "arrow-line-right", "PrevEdit": "skip-back", "NextEdit": "skip-forward",
    "Marker": "bookmark-simple", "Camera": "camera", "Loop": "repeat", "Wrench": "wrench", "Eye": "eye",
    "EyeOff": "eye-slash", "Speaker": "speaker-high", "Mute": "speaker-slash", "Lock": "lock-simple",
    "Unlock": "lock-simple-open", "SyncLock": "arrows-clockwise", "Mic": "microphone", "Folder": "folder",
    "Film": "film-strip", "Sequence": "film-slate", "Audio": "waveform", "Image": "image",
    "Search": "magnifying-glass", "ListView": "list-bullets", "IconView": "squares-four", "Freeform": "cards",
    "NewItem": "file-plus", "Trash": "trash", "Home": "house", "Workspaces": "layout", "Magnet": "magnet-straight",
    "Link": "link-simple", "ExternalLink": "arrow-square-out", "Stopwatch": "timer", "Fx": "function",
    "Reset": "arrow-counter-clockwise", "Fullscreen": "corners-out", "Export": "export", "Import": "download-simple",
    "Gear": "gear-six", "Info": "info", "Captions": "closed-captioning", "Adjust": "sliders-horizontal",
    "Nest": "stack", "Undo": "arrow-u-up-left", "Redo": "arrow-u-up-right", "Bell": "bell",
    "Chat": "chat-circle-dots", "Globe": "globe", "Code": "code", "Preset": "sliders", "Grid": "grid-four",
    "Proxy": "picture-in-picture", "Offline": "link-break", "TrackMaskBack": "rewind",
    "TrackMaskBackFrame": "caret-left", "TrackMaskFwdFrame": "caret-right", "TrackMaskFwd": "fast-forward",
    "SortIcons": "sort-ascending", "Automate": "columns", "Star": "star", "ArrowUp": "arrow-up",
    "Drive": "hard-drive", "Network": "network", "Clock": "clock", "Monitor": "monitor", "Sun": "sun",
    "Moon": "moon", "Eyedropper": "eyedropper", "ZoomIn": "magnifying-glass-plus",
    "ZoomOut": "magnifying-glass-minus", "FitWidth": "arrows-out-line-horizontal", "Palette": "palette",
    "Music": "music-notes", "Robot": "robot", "MapPin": "map-pin-line",
}

# Our own drawings: (30 % fill path, 16-unit stroke path) on the 256 grid.
OWN = {
    "Split": ("M32 72h80v112H32zM144 72h80v112h-80z",
              "M104 72H40a8 8 0 0 0-8 8v96a8 8 0 0 0 8 8h64M152 72h64a8 8 0 0 1 8 8v96a8 8 0 0 1-8 8h-64M128 32v192"),
    "TrimStart": ("M128 72h88v112h-88z",
                  "M128 72h88a8 8 0 0 1 8 8v96a8 8 0 0 1-8 8h-88M128 32v192M56 100l32 28-32 28M88 128H28"),
    "TrimEnd": ("M40 72h88v112H40z",
                "M128 72H40a8 8 0 0 0-8 8v96a8 8 0 0 0 8 8h88M128 32v192M200 100l-32 28 32 28M168 128h60"),
    "CloseGap": ("M24 72h48v112H24zM184 72h48v112h-48z",
                 "M24 72h48v112H24zM184 72h48v112h-48zM92 128h24M164 128h-24M104 112l16 16-16 16M152 112l-16 16 16 16"),
    "Slip": ("M72 72h112v112H72z",
             "M72 72h112v112H72zM44 104l-24 24 24 24M212 104l24 24-24 24M104 128h48"),
    "Slide": ("M88 72h80v112H88z",
              "M88 72h80v112H88zM24 72h24v112H24M232 72h-24v112h24M112 128h32"),
    "TrackSelectFwd": ("M144 72h80v112h-80z", "M144 72h80v112h-80M24 128h88M80 92l36 36-36 36"),
    "TrackSelectBack": ("M32 72h80v112H32z", "M112 72H32v112h80M232 128h-88M176 92l-36 36 36 36"),
    "Ripple": ("M136 72h88v112h-88z", "M160 72h64v112h-64M128 48h-24v160h24M72 100l-32 28 32 28M40 128h40"),
    "Rolling": ("M32 72h72v112H32zM152 72h72v112h-72z",
                "M128 40v176M64 100l-28 28 28 28M192 100l28 28-28 28M40 128h56M160 128h56"),
    "MarkIn": ("M104 56h64v144h-64z", "M168 48h-40a16 16 0 0 0-16 16v40l-24 24 24 24v40a16 16 0 0 0 16 16h40"),
    "MarkOut": ("M88 56h64v144H88z", "M88 48h40a16 16 0 0 1 16 16v40l24 24-24 24v40a16 16 0 0 1-16 16H88"),
    "Insert": ("M24 128h72v80H24zM160 128h72v80h-72z",
               "M24 128h72v80H24zM160 128h72v80h-72zM128 32v144M96 144l32 32 32-32"),
    "Overwrite": ("M64 144h128v64H64z", "M24 144h208v64H24zM128 32v72M96 76l32 32 32-32M64 144v64M192 144v64"),
    "Lift": ("M24 144h56v64H24zM176 144h56v64h-56z",
             "M24 144h56v64H24zM176 144h56v64h-56zM128 176V48M92 84l36-36 36 36"),
    "Extract": ("M24 144h72v64H24zM160 144h72v64h-72z",
                "M24 144h72v64H24zM160 144h72v64h-72zM128 120V40M96 72l32-32 32 32M112 176h32"),
    "Keyframe": ("M128 40l88 88-88 88-88-88z", "M128 40l88 88-88 88-88-88z"),
    "ZoomClip": ("M80 96h96v64H80z", "M80 96h96v64H80zM48 72v112M208 72v112"),
}


def phosphor(core, name):
    svg = (core / "assets/duotone" / f"{name}-duotone.svg").read_text()
    inner = re.search(r"<svg[^>]*>(.*)</svg>", svg, re.S).group(1)
    return inner.replace('opacity="0.2"', 'opacity="0.3"')


def own(fill, stroke):
    return (f'<path d="{fill}" opacity="0.3"/><path d="{stroke}" fill="none" stroke="#000" stroke-width="16" '
            'stroke-linecap="round" stroke-linejoin="round"/>')


def main():
    core = Path(sys.argv[1])
    clash = PHOSPHOR.keys() & OWN.keys()
    assert not clash, clash
    icons = {k: phosphor(core, v) for k, v in PHOSPHOR.items()} | {k: own(*v) for k, v in OWN.items()}
    out = ["//! The interface icons as SVG documents, built by `scripts/gs-ui-icons.py`: do not edit by hand.",
           "//!",
           "//! Phosphor Icons 2.1.1 duotone (MIT, `icons/LICENSE-phosphor.txt`), adapted, and Gradespace Ltd's own drawings",
           "//! on the same grid. `icons/MAPPING.md` says where each one comes from.",
           "",
           "/// `gsv.<Icon variant>` and its document, sorted by name.",
           "#[rustfmt::skip]",
           "pub static ART: &[(&str, &[u8])] = &["]
    for k in sorted(icons):
        out.append(f'    ("gsv.{k}", br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">{icons[k]}</svg>"##),')
    ART.write_text("\n".join(out + ["];", ""]))
    rows = ["# Icon mapping", "",
            "Built by `scripts/gs-ui-icons.py` into `src/icon_art.rs`. Icons not listed (chevrons, the menu mark, close, plus)",
            "are drawn in code in `src/icons.rs`, which keeps them crisp at their very small sizes.", "",
            "| Icon | Drawing | Source |", "| --- | --- | --- |"]
    for k in sorted(icons):
        rows.append(f"| `{k}` | `{PHOSPHOR[k]}` | Phosphor Icons (MIT), adapted |" if k in PHOSPHOR else f"| `{k}` | drawn | Gradespace Ltd, original |")
    MAPPING.write_text("\n".join(rows) + "\n")
    print(len(icons), "icons")


main()
