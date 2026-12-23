#!/usr/bin/env python3
"""Builds the manual of the CAPIO components, in target/manual/html.

The manual of the latest releases is at the root, and that of the development branches in master/.
Needs Python 3.11, git, CMake and a C++17 compiler; it fetches Doxygen, the theme and the sources.

  manual/build.py                            both manuals
  manual/build.py master                     only one of them
  CAPIO_SOURCE_DIR=~/capio manual/build.py master    with a local copy of a component
  manual/build.py check capio ~/capio        check the comments of a component, for its CI
"""

import html
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

DOXYGEN = "1.14.0"
THEME = "v2.5.0"

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = ROOT / "target" / "manual"
THEME_DIR = HERE / "theme"
# Where each manual is, below target/manual/html
PLACES = {"release": Path("."), "master": Path("master")}
TITLES = {"release": "latest releases", "master": "development version"}


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, **options)


def git(folder, *command):
    return run("git", "-C", folder, *command, capture_output=True, text=True).stdout.strip()


def tools():
    """Doxygen and the theme, fetched the first time."""
    folder = OUT / "tools"
    folder.mkdir(parents=True, exist_ok=True)
    doxygen = folder / f"doxygen-{DOXYGEN}" / "bin" / "doxygen"
    if not doxygen.exists():
        name = f"Release_{DOXYGEN.replace('.', '_')}/doxygen-{DOXYGEN}.linux.bin.tar.gz"
        with urllib.request.urlopen(f"https://github.com/doxygen/doxygen/releases/download/{name}") as reply:
            tarfile.open(fileobj=io.BytesIO(reply.read())).extractall(folder, filter="data")
    theme = folder / f"theme-{THEME}"
    if not theme.exists():
        run("git", "clone", "-q", "-c", "advice.detachedHead=false", "--depth", "1", "--branch", THEME,
            "https://github.com/jothepro/doxygen-awesome-css.git", theme)
    return doxygen, theme


def source(name, component, version):
    """The sources of a component at the version that a manual documents, and the name of the version."""
    if local := os.environ.get(f"{name.upper()}_SOURCE_DIR"):
        return Path(local).resolve(), "local copy"
    clone = OUT / "clones" / name
    if not clone.exists():
        run("git", "clone", "-q", "--filter=blob:none", "--no-checkout", component["repository"], clone)
    git(clone, "fetch", "-q", "--tags", "--prune", "origin")
    wanted = component["release"] if version == "release" else f"origin/{component['master']}"
    commit = git(clone, "rev-parse", f"{wanted}^{{commit}}")
    folder = OUT / "sources" / version / name
    if not folder.exists():
        git(clone, "worktree", "prune")
        git(clone, "worktree", "add", "-q", "--detach", folder, commit)
    git(folder, "checkout", "-q", "--detach", commit)
    return folder, component["release"].lstrip("v") if version == "release" else commit[:7]


def pages(name, component, version, folder):
    """The pages of a component, those of its release if they were kept."""
    kept = component.get("release_pages") if version == "release" else None
    if not kept:
        shutil.copytree(HERE / name, folder / name)
        return
    packed = run("git", "-C", ROOT, "archive", kept, f"manual/{name}", capture_output=True).stdout
    unpacked = folder / "kept"
    tarfile.open(fileobj=io.BytesIO(packed)).extractall(unpacked, filter="data")
    shutil.move(unpacked / "manual" / name, folder / name)
    shutil.rmtree(unpacked)


# ---- the options of the CAPIO server, from the template that the server writes

SETTING = re.compile(r'^( *)(?:# )?([a-z0-9_]+): ("(?:[^"\\]|\\.)*"|-?\d+|true|false)$')
HEADER = re.compile(r"^( *)(?:# )?(- )?([a-z0-9_]+):$")


def options_anchor(key):
    return "option_" + re.sub(r"\W", "_", key)


def read_options(template):
    """The groups of the template: (title, introduction, [(key, default, help)])."""
    groups, path, notes = [], [], []
    lines = template.splitlines()
    for number, line in enumerate(lines):
        following = lines[number + 1] if number + 1 < len(lines) else ""
        if re.fullmatch(r"# -+", following):
            groups.append((line[2:], [], []))
            notes = []
        elif re.fullmatch(r"# -+", line) or not groups:
            continue
        elif match := HEADER.match(line):
            depth = len(match[1]) + (2 if match[2] else 0)
            path = [part for part in path if part[0] < depth] + [(depth, match[3])]
        elif match := SETTING.match(line):
            path = [part for part in path if part[0] < len(match[1])]
            names = [part[1] for part in path] + [match[2]]
            groups[-1][2].append((".".join(names), match[3], " ".join(notes)))
            notes = []
        elif line.strip().startswith("# "):
            notes.append(line.strip()[2:])
        elif notes and not groups[-1][2]:
            groups[-1][1].extend(notes)
            notes = []
    return groups


def options_page(capio, build):
    """The options that the server of these sources has, as Markdown, and their keys."""
    quiet = {"stdout": subprocess.DEVNULL}
    run("cmake", "-S", ROOT / "native", "-B", build, "-DCMAKE_BUILD_TYPE=Release", "-Wno-dev",
        f"-DFETCHCONTENT_SOURCE_DIR_CAPIO={capio}", **quiet)
    run("cmake", "--build", build, "--target", "options_template", "--parallel", **quiet)
    template = run(build / "options_template", capture_output=True, text=True).stdout
    text, keys = [], []
    for title, introduction, options in read_options(template):
        text += [f"## {title}", "", " ".join(introduction), ""]
        for key, default, notes in options:
            keys.append(key)
            # the template speaks of the file that it is in
            notes = notes.replace(" (used when the setting is not in this file)", "")
            default = "empty" if default == '""' else f"`{default.strip(chr(34))}`"
            notes = html.escape(notes, quote=False).replace("*", "\\*").replace("_", "\\_").replace("@", "\\@")
            text += [f"@anchor {options_anchor(key)}", f"**`{key}`** (default: {default})<br>", notes, ""]
    if len(keys) < 20:
        sys.exit(f"only {len(keys)} options found: the template of capio_server has changed")
    return "\n".join(text), keys


# ---- the menu, and the page of the components

def guide(folder, name, kind):
    """The label of a guide, and those of its pages, from its index."""
    text = (folder / name / kind / "index.md").read_text()
    label = re.search(r"^# .*\{#(\w+)\}", text)[1]
    return label, re.findall(r'@subpage (\w+) "([^"]+)"', text)


def layout(doxygen, folder, components, version):
    run(doxygen, "-l", folder / "layout.xml", stdout=subprocess.DEVNULL)
    page = '<tab type="user" visible="yes" url="{}" title="{}"/>'.format
    group = '<tab type="usergroup" visible="yes" url="{}" title="{}">'.format
    menu = ["<navindex>", '<tab type="mainpage" visible="yes" title="Home"/>']
    for name, component in components.items():
        menu.append(group(f"@ref {name}_user", component["title"]))
        for kind, title in ("user", "User guide"), ("developer", "Developer guide"):
            label, entries = guide(folder / "pages", name, kind)
            menu.append(group(f"@ref {label}", title))
            menu += [page(f"@ref {ref}", html.escape(entry[0].upper() + entry[1:])) for ref, entry in entries]
            menu.append("</tab>")
        menu.append("</tab>")
    menu.append(group("classlist", "Source code").replace('url="classlist"', 'url="annotated.html"'))
    for kind, title in (("classlist", "Classes"), ("hierarchy", "Class hierarchy"), ("namespacelist", "Namespaces"),
                        ("filelist", "Files")):
        menu.append(f'<tab type="{kind}" visible="yes" title="{title}" intro=""/>')
    menu.append("</tab>")
    menu.append(group("index.html", "Latest releases" if version == "release" else "Development version"))
    menu.append(page("index.html" if version == "release" else "../index.html", "Latest releases"))
    menu.append(page("master/index.html" if version == "release" else "index.html", "Development version"))
    menu += ["</tab>", "</navindex>"]
    path = folder / "layout.xml"
    path.write_text(re.sub(r"<navindex>.*?</navindex>", lambda _: "\n".join(menu), path.read_text(), flags=re.S))


def table(components, versions, kind):
    """The table of the components, for the first page."""
    note = {"release": "This is the manual of the latest releases. The [development version](master/index.html) has its own.",
            "master": "> [!NOTE]\n> This is the manual of the development version: it describes changes that are not released yet. "
                      "The [latest releases](../index.html) have their own."}
    rows = ["| Component | Version | Guides |", "|---|---|---|"]
    for name, component in components.items():
        rows.append(f"| {component['title']} | {versions[name]} | @ref {name}_user \"User guide\", "
                    f"@ref {name}_developer \"developer guide\" |")
    return "\n".join([*rows, "", note[kind]])


def document(doxygen, theme, folder, inputs, strip, **settings):
    """Run Doxygen in folder/pages, and return its warnings."""
    settings |= {"MANUAL_OUT": folder, "MANUAL_THEME": THEME_DIR, "MANUAL_AWESOME": theme,
                 "MANUAL_INPUT": " ".join(map(str, inputs)), "MANUAL_STRIP": strip}
    run(doxygen, THEME_DIR / "Doxyfile", cwd=folder / "pages",
        env={**os.environ, **{key: str(value) for key, value in settings.items()}})
    return [line for line in (folder / "warnings.log").read_text().splitlines() if line.strip()]


def check(component, sources):
    """Fail if a comment in the sources of a component is wrong."""
    doxygen, theme = tools()
    folder = OUT / "check"
    shutil.rmtree(folder, ignore_errors=True)
    (folder / "pages").mkdir(parents=True)
    warnings = document(doxygen, theme, folder, [sources / part for part in component["sources"]], sources,
                        MANUAL_VERSION="", MANUAL_LAYOUT="", MANUAL_FIRST="")
    if warnings:
        sys.exit("\n".join(warnings))
    print("The comments are correct.")


def build(version, components, fetched, doxygen, theme):
    folder = OUT / version
    shutil.rmtree(folder, ignore_errors=True)
    (folder / "pages").mkdir(parents=True)
    versions, inputs, keys = {}, [folder / "pages"], []
    for name, component in components.items():
        pages(name, component, version, folder / "pages")
        if name not in fetched:
            versions[name] = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
            continue
        sources, versions[name] = fetched[name][version]
        # the paths of the reference begin with the name of the component
        (folder / "sources").mkdir(exist_ok=True)
        (folder / "sources" / component["title"]).symlink_to(sources)
        inputs += [folder / "sources" / component["title"] / part for part in component["sources"]]
    for part in (folder / "pages").glob("*/user/options.md"):
        text, keys = options_page((folder / "sources" / "CAPIO").resolve(), OUT / f"options-{version}")
        part.write_text(part.read_text().replace("<!-- options -->", text))
    first = (HERE / "index.md").read_text()
    (folder / "pages" / "index.md").write_text(first.replace("<!-- components -->", table(components, versions, version)))
    layout(doxygen, folder, components, version)

    warnings = document(doxygen, theme, folder, inputs, f"{folder / 'sources'} {folder / 'pages'}",
                        MANUAL_VERSION=TITLES[version], MANUAL_LAYOUT=folder / "layout.xml", MANUAL_FIRST="index.md")
    # the comments of the sources are checked in the repository of each component: a release cannot change
    if wrong := [line for line in warnings if line.startswith(str(folder / "pages"))]:
        sys.exit("\n".join([*wrong, f"The pages of the {TITLES[version]} have errors"]))
    # what the program links to
    places = {key: f"capio_options.html#{options_anchor(key)}" for key in keys}
    (folder / "html" / "options.json").write_text(json.dumps(places))
    for unused in (folder / "html").glob("*.map"):
        unused.unlink()
    return folder / "html"


def main():
    components = tomllib.loads((HERE / "components.toml").read_text())
    wanted = sys.argv[1:] or list(PLACES)
    if len(wanted) == 3 and wanted[0] == "check" and "sources" in components.get(wanted[1], {}):
        return check(components[wanted[1]], Path(wanted[2]).resolve())
    if set(wanted) - set(PLACES):
        sys.exit(__doc__)
    doxygen, theme = tools()

    def fetch(item):
        name, component = item
        return name, {version: source(name, component, version) for version in wanted}

    with ThreadPoolExecutor() as together:
        fetched = dict(together.map(fetch, ((n, c) for n, c in components.items() if "repository" in c)))
        folders = together.map(lambda version: build(version, components, fetched, doxygen, theme), wanted)
        built = dict(zip(wanted, folders))
    site = OUT / "html"
    shutil.rmtree(site, ignore_errors=True)
    for version in sorted(built, key=lambda version: len(PLACES[version].parts)):
        shutil.copytree(built[version], site / PLACES[version], dirs_exist_ok=True)
    print(site / PLACES[wanted[0]] / "index.html")


if __name__ == "__main__":
    main()
