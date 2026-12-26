#!/usr/bin/env python3
"""Builds the manuals of the CAPIO components, in target/manual/html.

That of the latest release of a component is in <component>/, and that of its development branch in
master/<component>/. nav.json has the pages of each manual, search.json what can be searched in it,
and options.json where the options of the server are: the window of capio-tools reads them.
Needs Python 3.11, git, CMake and a C++17 compiler; it fetches Doxygen, the theme and the sources.
Doxygen is that of its release on Linux x86_64 and macOS, built from its sources elsewhere (with
flex and bison), or the one that $DOXYGEN names.

  manual/build.py                            both versions
  manual/build.py master                     only one of them
  CAPIO_SOURCE_DIR=~/capio manual/build.py master    with a local copy of a component
  manual/build.py check capio ~/capio        check the comments of a component, for its CI
"""

import html
import io
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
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
TOOLS = "https://github.com/High-Performance-IO/capio-tools/blob/master/docs"


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, **options)


def git(folder, *command):
    return run("git", "-C", folder, *command, capture_output=True, text=True).stdout.strip()


def doxygen(folder):
    """Doxygen DOXYGEN for this machine: $DOXYGEN, else its release for Linux on x86_64 or for macOS,
    else built from its sources, which needs flex and bison too. It is kept for the next time."""
    if given := os.environ.get("DOXYGEN"):
        return Path(given)
    system, machine = platform.system(), platform.machine().lower()
    home = folder / f"doxygen-{DOXYGEN}-{system}-{machine}".lower()
    binary = home / "doxygen"
    if binary.exists():
        return binary
    home.mkdir(parents=True, exist_ok=True)
    release = f"https://github.com/doxygen/doxygen/releases/download/Release_{DOXYGEN.replace('.', '_')}"
    with tempfile.TemporaryDirectory(dir=home) as work:
        work = Path(work)
        if system == "Linux" and machine in ("x86_64", "amd64"):
            with urllib.request.urlopen(f"{release}/doxygen-{DOXYGEN}.linux.bin.tar.gz") as reply:
                tarfile.open(fileobj=io.BytesIO(reply.read())).extractall(work, filter="data")
            found = work / f"doxygen-{DOXYGEN}" / "bin" / "doxygen"
        elif system == "Darwin":
            image, mounted = work / "doxygen.dmg", work / "mounted"
            urllib.request.urlretrieve(f"{release}/Doxygen-{DOXYGEN}.dmg", image)
            run("hdiutil", "attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint", mounted, image)
            try:
                found = work / "doxygen"
                shutil.copy2(mounted / "Doxygen.app" / "Contents" / "Resources" / "doxygen", found)
            finally:
                run("hdiutil", "detach", "-quiet", mounted)
        else:
            found = None
        # the release for macOS is for x86_64: without Rosetta, Doxygen is built here
        if found is None or not runs(found):
            found = doxygen_from_sources(release, work, f"{system} on {machine}")
        found.chmod(0o755)
        # whole or not at all: an interrupted fetch is not taken for Doxygen the next time
        found.replace(binary)
    return binary


def runs(program):
    """Whether `program` runs on this machine."""
    try:
        return subprocess.run([program, "--version"], capture_output=True).returncode == 0
    except OSError:
        return False


def doxygen_from_sources(release, work, machine):
    """Doxygen built from its sources in `work`, for a machine that its releases are not for."""
    with urllib.request.urlopen(f"{release}/doxygen-{DOXYGEN}.src.tar.gz") as reply:
        tarfile.open(fileobj=io.BytesIO(reply.read())).extractall(work, filter="data")
    sources, build = work / f"doxygen-{DOXYGEN}", work / "build"
    print(f"Building Doxygen {DOXYGEN}: none of its releases runs on {machine}", file=sys.stderr)
    run("cmake", "-S", sources, "-B", build, "-DCMAKE_BUILD_TYPE=Release", stdout=subprocess.DEVNULL)
    run("cmake", "--build", build, "--target", "doxygen", "--parallel", stdout=subprocess.DEVNULL)
    return build / "bin" / "doxygen"


def tools():
    """Doxygen and the theme, fetched the first time."""
    folder = OUT / "tools"
    folder.mkdir(parents=True, exist_ok=True)
    theme = folder / f"theme-{THEME}"
    if not theme.exists():
        run("git", "clone", "-q", "-c", "advice.detachedHead=false", "--depth", "1", "--branch", THEME,
            "https://github.com/jothepro/doxygen-awesome-css.git", theme)
    return doxygen(folder), theme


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


# ---- the menu, the first page and the links

SOURCE = (("classlist", "annotated", "Classes"), ("hierarchy", "hierarchy", "Class hierarchy"),
          ("namespacelist", "namespaces", "Namespaces"), ("filelist", "files", "Files"))
LINK = re.compile(r"\]\(\.\./\.\./(\w+)/(\w+/(\w+)\.md)")


def connect(folder):
    """Doxygen sees one component: make the links between components lead to the pages of the other manual."""
    def address(link):
        name, path, page = link.groups()
        if not (folder / name).exists():
            return f"]({TOOLS}/{page}.md"
        label = re.search(r"^# .*\{#(\w+)\}", (folder / name / path).read_text())[1]
        return f"](../{name}/{label}.html"

    for page in folder.glob("*/*/*.md"):
        # Doxygen finds an image by its name
        page.write_text(LINK.sub(address, page.read_text()).replace("](../media/", "]("))


def guides(folder):
    """The guides of a component, with their pages, from the index of each one."""
    found = []
    for kind, title in ("user", "User guide"), ("developer", "Developer guide"):
        text = (folder / kind / "index.md").read_text()
        entries = re.findall(r'@subpage (\w+) "([^"]+)"', text)
        found.append({"title": title, "page": re.search(r"^# .*\{#(\w+)\}", text)[1],
                      "pages": [[entry[0].upper() + entry[1:], label] for label, entry in entries]})
    return found


def layout(doxygen, folder, name, version, found):
    run(doxygen, "-l", folder / "layout.xml", stdout=subprocess.DEVNULL)
    page = '<tab type="user" visible="yes" url="{}" title="{}"/>'.format
    group = '<tab type="usergroup" visible="yes" url="{}" title="{}">'.format
    menu = ["<navindex>"]
    for guide in found:
        menu.append(group(f"{guide['page']}.html", guide["title"]))
        menu += [page(f"{label}.html", html.escape(title)) for title, label in guide["pages"]]
        menu.append("</tab>")
    menu.append(group("annotated.html", "Source code"))
    menu += [f'<tab type="{kind}" visible="yes" title="{title}" intro=""/>' for kind, _, title in SOURCE]
    menu.append("</tab>")
    other = (f"../master/{name}/index.html", "Development version") if version == "release" else \
            (f"../../{name}/index.html", "Latest release")
    menu += [page(*other), page("../index.html" if version == "release" else "../../index.html", "All components")]
    menu.append("</navindex>")
    path = folder / "layout.xml"
    path.write_text(re.sub(r"<navindex>.*?</navindex>", lambda _: "\n".join(menu), path.read_text(), flags=re.S))


def first_page(component, found, version):
    """The first page of the manual of a component."""
    note = "" if version == "release" else \
        "\n> [!NOTE]\n> This is the manual of the development version: it describes changes that are not released yet.\n"
    links = "\n".join(f"- @ref {guide['page']} \"{guide['title']}\"" for guide in found)
    return f"# {component['title']} documentation\n\n{component['about']}\n{note}\n{links}\n- [Source code](annotated.html)\n"


ENTRY = re.compile(r"\['((?:[^'\\]|\\.)*)',\[(.*)\]\](?:,)?$")
PLACE = re.compile(r"\['\.\./([^']+)',\d,'((?:[^'\\]|\\.)*)'\]")
HEADING = re.compile(r'<h[1-4] class="dox(?:sub)*section"><a class="anchor" id="([^"]+)"></a>\s*(.*?)</h[1-4]>', re.S)


def search(folder, found):
    """What can be searched: the pages and their headings, then the names of the source code."""
    plain = lambda text: html.unescape(re.sub(r"<[^>]+>", "", text)).strip()
    entries, own = [], set()
    for guide in found:
        for title, label in [[guide["title"], guide["page"]], *guide["pages"]]:
            own.add(f"{label}.html")
            entries.append([title, guide["title"], f"{label}.html"])
            text = (folder / f"{label}.html").read_text()
            entries += [[plain(heading), title, f"{label}.html#{anchor}"] for anchor, heading in HEADING.findall(text)]
    names = {}
    for part in folder.glob("search/all_*.js"):
        for line in part.read_text().splitlines():
            if not (match := ENTRY.search(line.strip())):
                continue
            # the name, and then each place that has it, with its scope
            name = re.match(r"'((?:[^'\\]|\\.)*)'", match[2])[1]
            for place, scope in PLACE.findall(match[2]):
                if place.split("#")[0] not in own | {"index.html"} and not name.endswith(".md"):
                    names.setdefault((plain(name), plain(scope)), place)
    return entries + [[*name, place] for name, place in sorted(names.items())]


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
                        MANUAL_NAME="CAPIO", MANUAL_VERSION="", MANUAL_LAYOUT="", MANUAL_FIRST="",
                        MANUAL_LOGO="")
    if warnings:
        sys.exit("\n".join(warnings))
    print("The comments are correct.")


def prepare(version, components):
    """The pages of every component, before Doxygen reads them."""
    folder = OUT / version
    shutil.rmtree(folder, ignore_errors=True)
    (folder / "pages").mkdir(parents=True)
    for name, component in components.items():
        pages(name, component, version, folder / "pages")
    connect(folder / "pages")


def build(version, name, component, fetched, doxygen, theme):
    """The manual of one version of a component."""
    folder = OUT / version / name
    folder.mkdir()
    shutil.move(OUT / version / "pages" / name, folder / "pages")
    sources, number = fetched
    (folder / "sources").mkdir()
    code = folder / "sources" / component["title"]
    code.symlink_to(sources)
    keys = []
    if (page := folder / "pages" / "user" / "options.md").exists():
        text, keys = options_page(code.resolve(), OUT / f"options-{version}")
        page.write_text(page.read_text().replace("<!-- options -->", text))
    found = guides(folder / "pages")
    (folder / "pages" / "index.md").write_text(first_page(component, found, version))
    layout(doxygen, folder, name, version, found)

    inputs = [folder / "pages", *(code / part for part in component["sources"])]
    warnings = document(doxygen, theme, folder, inputs, f"{code} {folder / 'pages'}", MANUAL_NAME=component["title"],
                        MANUAL_VERSION=number, MANUAL_LAYOUT=folder / "layout.xml", MANUAL_FIRST="index.md",
                        MANUAL_LOGO=ROOT / "assets/icons" / f"{component['icon']}.svg")
    # the comments of the sources are checked in the repository of each component: a release cannot change
    if wrong := [line for line in warnings if line.startswith(str(folder / "pages"))]:
        sys.exit("\n".join([*wrong, f"The pages of {component['title']} ({version}) have errors"]))
    out = folder / "html"
    for guide in found:
        for label in [guide["page"], *(label for _, label in guide["pages"])]:
            if not (out / f"{label}.html").is_file():
                sys.exit(f"{component['title']} ({version}): the index names {label}, which is no page")
            for image in re.findall(r'<img src="([^"]+)"', (out / f"{label}.html").read_text()):
                if not (out / image).is_file():
                    sys.exit(f"{component['title']} ({version}): {label} has no image {image}")
    (out / "search.json").write_text(json.dumps(search(out, found)))
    source_code = [[title, page] for _, page, title in SOURCE if (out / f"{page}.html").is_file()]
    (out / "nav.json").write_text(json.dumps({"title": component["title"], "version": number, "guides": found,
                                              "source": source_code}))
    if keys:
        (out / "options.json").write_text(
            json.dumps({key: f"capio_options.html#{options_anchor(key)}" for key in keys}))
    for unused in out.glob("*.map"):
        unused.unlink()
    return out


def main():
    components = tomllib.loads((HERE / "components.toml").read_text())
    wanted = sys.argv[1:] or list(PLACES)
    if len(wanted) == 3 and wanted[0] == "check" and wanted[1] in components:
        return check(components[wanted[1]], Path(wanted[2]).resolve())
    if set(wanted) - set(PLACES):
        sys.exit(__doc__)
    doxygen, theme = tools()

    def fetch(item):
        name, component = item
        return name, {version: source(name, component, version) for version in wanted}

    with ThreadPoolExecutor() as together:
        fetched = dict(together.map(fetch, components.items()))
        for version in wanted:
            prepare(version, components)
        parts = [(version, name) for version in wanted for name in components]
        built = list(together.map(lambda part: build(*part, components[part[1]], fetched[part[1]][part[0]], doxygen, theme),
                                  parts))
    site = OUT / "html"
    shutil.rmtree(site, ignore_errors=True)
    for (version, name), folder in zip(parts, built):
        shutil.copytree(folder, site / PLACES[version] / name)
    print(site)


if __name__ == "__main__":
    main()
