#!/usr/bin/env python3
"""Collect every licence text a Mac build must carry into one folder.

    python3 scripts/gs-licences.py <package>[,<package>...] <out folder> [target]

Copies the repository's own notices, then writes THIRD-PARTY.txt: each Rust package compiled into
a <package> (name every program the app carries), its version, its licence, and the licence files from
that package's own source. Packages used only for tests or while building are left out. Reads the
local package cache; no network. A package that ships no licence file is listed with its authors and
the text that applies to it. Exits with an error if a package names no licence, or if no text for its
licence is in the folder.
"""
import json, re, shutil, subprocess, sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
NAME = re.compile(r"^(un)?licen[cs]e|^copying|^copyright|^notice|^ofl", re.I)


def texts(folder: Path, root: Path):
    """Licence files beside the package, or, for a package in a workspace, at the workspace's top."""
    while True:
        found = sorted(p for p in folder.iterdir() if p.is_file() and NAME.match(p.name) and p.suffix not in {".rs", ".py"})
        found += sorted(p for d in folder.iterdir() if d.is_dir() and re.match(r"licen[cs]es?$", d.name, re.I) for p in d.rglob("*") if p.is_file())
        if found or folder == root or folder.parent == folder:
            return found
        folder = folder.parent


def main() -> int:
    if len(sys.argv) not in (3, 4):
        print(__doc__, file=sys.stderr)
        return 2
    wanted, out = sys.argv[1].split(","), Path(sys.argv[2])
    target = sys.argv[3] if len(sys.argv) == 4 else "aarch64-apple-darwin"
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version=1", "--locked", "--offline", "--filter-platform", target],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    members = {packages[i]["name"]: i for i in meta["workspace_members"]}
    if missing := [w for w in wanted if w not in members]:
        print("Not a package of this workspace: " + ", ".join(missing), file=sys.stderr)
        return 1
    start = [members[w] for w in wanted]
    used, todo = set(), start[:]
    while todo:
        at = todo.pop()
        if at in used:
            continue
        used.add(at)
        todo += [d["pkg"] for d in nodes[at]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

    out.mkdir(parents=True, exist_ok=True)
    for name in ("NOTICE", "LICENSE-MIT", "LICENSE-APACHE", "ATTRIBUTION.md"):
        shutil.copyfile(ROOT / name, out / name)
    if (ROOT / "licenses").is_dir():
        shutil.copytree(ROOT / "licenses", out / "licenses", dirs_exist_ok=True)

    ours = set(meta["workspace_members"])
    rows, bodies, bare, mpl, shared, unnamed = [], defaultdict(list), [], {}, defaultdict(list), []
    for p in sorted((packages[i] for i in used - ours), key=lambda p: (p["name"], p["version"])):
        label = f'{p["name"]} {p["version"]}'
        folder = Path(p["manifest_path"]).parent
        # A git package may keep its licence at the top of its checkout; a registry one never does.
        root = folder
        if (p["source"] or "").startswith("git+"):
            while root.parent != root and not (root / ".git").exists() and not (root / ".cargo-ok").exists():
                root = root.parent
        licence = p["license"] or (f'see {p["license_file"]}' if p["license_file"] else "")
        found = texts(folder, root)
        if p["license_file"] and (folder / p["license_file"]).is_file():
            named = (folder / p["license_file"]).resolve()
            if named not in [f.resolve() for f in found]:
                found.append(named)
        if not licence and not found:
            unnamed.append(label)
        if not found:
            bare.append((label, licence, p["repository"] or "", ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"])))
        elif p["repository"]:
            shared[p["repository"]].append((label, licence))
        rows.append(f"{label}  ({licence or 'see its text below'})")
        if "MPL-2.0" in licence:
            registry = (p["source"] or "").startswith("registry+")
            mpl[label] = f'https://crates.io/crates/{p["name"]}/{p["version"]}' if registry else p["repository"] or p["source"] or ""
        for f in found:
            body = f.read_text(encoding="utf-8", errors="replace").strip().replace("\r\n", "\n")
            if body and label not in bodies[body]:
                bodies[body].append(label)
    line = "=" * 78
    doc = ["Open source packages in this app", "", f"{len(rows)} packages. The full licence texts follow the list.", ""]
    doc += rows + [""]
    uncovered = []
    if bare:
        doc += ["No licence file in the package", "These name a licence but ship no text. Each line says which text applies.", ""]
    for label, licence, repository, authors in bare:
        twin = next((n for n, l in shared[repository] if l == licence), None) if repository else None
        mozilla = next((n for b, u in bodies.items() if b.startswith("Mozilla Public License") for n in u if n in mpl), None)
        if twin:
            text = f"the text used by {twin}, from the same project"
        elif "MIT" in licence:
            text = "the MIT licence at the end of this file"
        elif "Apache-2.0" in licence:
            text = "the Apache licence 2.0, in LICENSE-APACHE beside this file"
        elif "MPL-2.0" in licence and mozilla:
            text = f"the Mozilla Public License 2.0, printed below for {mozilla}"
        else:
            text = "none"
            uncovered.append(f"{label} ({licence})")
        doc.append(f"{label}  ({licence})  {repository}".rstrip())
        doc.append(f"    By {authors or 'its contributors'}. Licence text: {text}.")
    if bare:
        doc.append("")
    if mpl:
        doc += ["Source code of the packages under the Mozilla Public License 2.0", "It can be downloaded free of charge from these pages.", ""]
        doc += [f"{label}  {link}" for label, link in mpl.items()] + [""]
    for body, users in sorted(bodies.items(), key=lambda b: (-len(b[1]), b[1])):
        doc += [line, "Used by: " + ", ".join(users), line, body, ""]
    doc += [line, "The MIT licence, for the packages above that ship no text", line, MIT, ""]
    (out / "THIRD-PARTY.txt").write_text("\n".join(doc) + "\n", encoding="utf-8")
    print(f"{sys.argv[1]}: {len(rows)} packages, {len(bodies)} different texts, {len(bare)} without a file")
    if unnamed:
        print("No licence named: " + ", ".join(unnamed), file=sys.stderr)
    if uncovered:
        print("No text for the licence of: " + ", ".join(uncovered), file=sys.stderr)
    if unnamed or uncovered:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
