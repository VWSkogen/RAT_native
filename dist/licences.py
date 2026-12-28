#!/usr/bin/env python3
"""Writes the licences of everything that is compiled into ratNative, or packed with it, to one text file.

Usage: python3 dist/licences.py OUTPUT. Needs cargo, and the documentation that comes with the Rust compiler.
Stops with an error if a library has no licence text; then add one to dist/licences/crates.
"""
import html
import json
import os
import re
import subprocess
import sys

TARGET = "x86_64-unknown-linux-gnu"
HERE = os.path.dirname(os.path.abspath(__file__))
RULE = "=" * 100
# Libraries that leave their licence text out of the published package.
MISSING = {"egui.txt": ["ecolor", "eframe", "egui", "egui-winit", "egui_glow", "emath", "epaint", "epaint_default_fonts"], "profiling.txt": ["profiling"]}
# What the Rust standard library for Linux contains. Rust's own list also has its build tools and other systems.
IN_RUST = {"addr2line", "adler2", "cfg-if", "gimli", "hashbrown", "libc", "libm", "memchr", "miniz_oxide", "object", "rustc-demangle", "rustc-literal-escaper"}
APPIMAGE = """The AppImage starts with a small program, the AppImage type 2 runtime (release 20251108), which contains the parts below.
Its source, build scripts and patches are at https://github.com/AppImage/type2-runtime. libfuse is under the LGPL 2.1; its
source is at https://github.com/libfuse/libfuse. The .deb package does not contain any of this."""


def run(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True, cwd=os.path.join(HERE, "..")).stdout


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def is_licence(name):
    return re.match(r"(?i)(licen[sc]e|copying|copyright|notice|unlicense)", name) and not name.endswith((".rs", ".html"))


def needed(licence, files):
    """If MIT is one of the choices and its text is there, the texts of the other choices are left out."""
    names = [n for n, _ in files]
    choices = re.split(r" OR |/", licence)
    if "MIT" in choices and " AND " not in licence and any("mit" in n.lower() for n in names):
        return [f for f in files if "mit" in f[0].lower() or re.match(r"(?i)(copyright|notice)", f[0])]
    return files


def crates():
    """(name and version, licence, address, [(file, text)]) for every library that is linked in."""
    tree = run("cargo", "tree", "--locked", "-e", "normal", "--target", TARGET, "--prefix", "none", "-f", "{p}")
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    for p in json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET))["packages"]:
        if (p["name"], "v" + p["version"]) not in linked or p["name"] == "ratNative":
            continue
        root = os.path.dirname(p["manifest_path"])
        files = []
        for folder, folders, names in os.walk(root):
            folders[:] = sorted(d for d in folders if d not in ("tests", "examples", "benches"))
            for n in sorted(names):
                if is_licence(n) or (p["name"] == "epaint_default_fonts" and n.endswith(".txt")):
                    path = os.path.join(folder, n)
                    files.append((os.path.relpath(path, root), read(path)))
        for name, users in MISSING.items():
            if p["name"] in users:
                files.insert(0, ("LICENSE-MIT", read(os.path.join(HERE, "licences", "crates", name))))
        yield p["name"] + " " + p["version"], p["license"] or "see below", p["repository"] or "", needed(p["license"] or "", files)


def rust_library():
    page = read(os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust/COPYRIGHT-library.html"))
    for part in page.split("<h3>📦 ")[1:]:
        name = part.split("</h3>")[0]
        if re.sub(r"-\d.*", "", name) not in IN_RUST:
            continue
        licence = re.search(r"<b>License:</b> ([^<]*)", part)
        files = re.findall(r"<summary><code>([^<]*)</code></summary>\s*<pre>(.*?)</pre>", part, re.S)
        licence = html.unescape(licence.group(1)) if licence else ""
        yield name, licence, "", needed(licence, [(html.unescape(n), html.unescape(t)) for n, t in files])


def section(title, entries, out):
    """Texts that several libraries share are printed once, under the names of all of them."""
    texts = {}
    for name, licence, address, files in entries:
        if not files:
            sys.exit(f"{name} ({licence}) has no licence text")
        for _, text in files:
            key = " ".join(text.split())
            texts.setdefault(key, (text.strip("\r\n"), []))[1].append(f"{name} ({licence}) {address}".strip())
    out.append(f"{RULE}\n{title}\n{RULE}\n")
    for text, users in texts.values():
        out.append("\n".join(dict.fromkeys(users)) + "\n\n" + re.sub(r"[ \t\r]+$", "", text, flags=re.M) + "\n\n" + "-" * 100 + "\n")


def main():
    out = ["ratNative itself is under the MIT licence, see LICENSE. It contains, or is packed with, the software and fonts below.\n"]
    libraries = list(crates())
    section("Libraries and fonts", libraries, out)
    standard = list(rust_library())
    # Rust's list is not complete in every version. The rest are libraries above, or have a text in dist/licences/rust.
    extra = os.path.join(HERE, "licences", "rust")
    listed = {re.sub(r"-\d.*", "", name) for name, *_ in standard}
    standard += [(n[:-4], "MIT OR Apache-2.0", "", [(n, read(os.path.join(extra, n)))]) for n in sorted(os.listdir(extra)) if n[:-4] not in listed]
    known = {re.sub(r"-\d.*", "", name) for name, *_ in standard} | {name.split()[0] for name, *_ in libraries}
    if IN_RUST - known:
        sys.exit(f"No licence text for these parts of Rust's standard library: {sorted(IN_RUST - known)}")
    licences = os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust/licenses")
    own = [("MIT", read(os.path.join(licences, "MIT.txt"))), ("LLVM", read(os.path.join(licences, "LLVM-exception.txt"))), ("Unicode", read(os.path.join(licences, "Unicode-3.0.txt")))]
    section("The Rust standard library, and what it is built from", [("Rust standard library, copyright The Rust Project Developers", "MIT OR Apache-2.0, small parts under the others", "https://thanks.rust-lang.org", own), *standard], out)
    folder = os.path.join(HERE, "licences", "appimage")
    section(APPIMAGE, [(n[:-4], "AppImage only", "", [(n, read(os.path.join(folder, n)))]) for n in sorted(os.listdir(folder))], out)
    with open(sys.argv[1], "w", encoding="utf-8") as f:
        f.write("\n".join(out))


main()
