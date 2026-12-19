#!/usr/bin/env python3
"""Give the Windows installer and the Linux packages Gradespace's names and ids.

Upstream's packaging names the product, its maker, its links, its Windows upgrade
identity and its app id. A fork must not ship under any of those: the Windows
upgrade code in particular would make our installer replace upstream's program.

Run again after merging an upstream release:

    python3 scripts/gs-packaging.py          # change files
    python3 scripts/gs-packaging.py --check  # only report what is left

It renames files that carry the app id, then rewrites text. The program files keep
their names (wordcraft, wordcraft-cli), as on the Mac.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

OLD_ID = "ai.storyteller.wordcraft"
NEW_ID = "com.gradespace.write"
OLD_UPGRADE = "075497F9-E861-45D0-9C7F-A74F8C34E6BA"
# Made once for Gradespace Write. Never change it after a release: Windows uses it to find
# the copy to update.
NEW_UPGRADE = "6E2B1C54-9A37-4D0E-B8F1-3C5A7D92E416"
SOURCE = "https://github.com/thegradespace/write"

# Applied to every tracked text file: the app id is one identity across code and packaging.
EVERYWHERE = [
    (OLD_ID, NEW_ID),
    ('developer id="ai.storyteller"', 'developer id="com.gradespace"'),
]

# Applied only under packaging/windows and packaging/linux, in this order.
PACKAGING = [
    # Components: our own GUIDs, made once. The files they stand for live in our folder, not
    # upstream's, and Windows counts a component's users by GUID across every installed product,
    # so sharing upstream's would let one uninstall break the other. Never change them after a release.
    ("855DCEC6-9285-444F-9382-9654B83B34F6", "600C5335-63C9-494D-9BDE-C299185D64DD"),
    ("EFF89E6A-F9B8-49F9-B3AE-E243347484B4", "D89264E1-035D-4284-A04C-4B555FB722C3"),
    (OLD_UPGRADE, NEW_UPGRADE),
    ("Learning Machines LLC", "Gradespace Ltd"),
    ("https://getartcraft.com/apps/wordcraft", SOURCE),
    ("https://discord.gg/artcraft", SOURCE + "/issues"),
    ("https://raw.githubusercontent.com/storytold/wordcraft/", "https://raw.githubusercontent.com/thegradespace/write/"),
    ("https://github.com/storytold/wordcraft", SOURCE),
    ("storytold/wordcraft", "thegradespace/write"),
    ("${GITHUB_ACTOR:-storytold}", "${GITHUB_ACTOR:-thegradespace}"),
    ("<wordcraft@storyteller.ai>", "<support@thegradespace.com>"),
    (r"ai\.storyteller\.wordcraft", r"com\.gradespace\.write"),
    ("ArtCraft Launcher", "Gradespace Suite"),
    ("WordCraft Nightly", "Gradespace Write Nightly"),
]
# File-type ids must be one word. The registry key is the product's name as written, spaces and
# all: upstream's installer check looks for "Software\<name>".
PACKAGING_RE = [
    (re.compile(r"(Software\\+)GradespaceWrite\b"), r"\1Gradespace Write"),
    (re.compile(r"\bWordCraft\.(?=[A-Z])"), "GradespaceWrite."),
    (re.compile(r"\bWordCraft\b"), "Gradespace Write"),
    (re.compile(r"\bArtCraft\b"), "Gradespace"),
    # "Gradespace" is longer than eight letters, so the installer stores the folder as
    # "short|long". Upstream's check compared the whole field, which only worked for "ArtCraft".
    (re.compile(r"(\$\w+\['CraftSuiteFolder'\]\[1\]) -ne 'Gradespace'"), r"(\1 -split '\\|')[-1] -ne 'Gradespace'"),
]

PACKAGING_DIRS = ("packaging/windows/", "packaging/linux/")
# storytold/craft-* are upstream's own libraries, which we still fetch from them.
LEFT = re.compile(r"WordCraft|ArtCraft|artcraft|storytold(?!/craft-)|Learning Machines|ai\.storyteller|storyteller\.ai|ai\\\.storyteller|" + OLD_UPGRADE)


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
