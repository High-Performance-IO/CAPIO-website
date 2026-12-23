#!/usr/bin/env python3
"""Adds the manuals to the website: in docs/, with pages at the old addresses that lead to them.

  manual/redirects.py <folder of the website>      after manual/build.py
"""

import shutil
import sys
from pathlib import Path

HTML = Path(__file__).resolve().parent.parent / "target" / "manual" / "html"
RUNNER = "md__2home_2runner_2work_2capio_2capio_2docs_2"
# The addresses of the sites that each component had, and the pages that replace them
MOVED = {
    "docs/middleware/index.html": "capio/capio_user",
    "docs/middleware/posix/index.html": "capio/capio_system_calls",
    "docs/middleware/server/index.html": "capio/capio_new_backend",
    "docs/coord-language/index.html": "capiocl/capiocl_user",
    "capio/index.html": "capio/capio_user",
    f"capio/d4/d09/{RUNNER}installation.html": "capio/capio_installation",
    f"capio/d4/dbb/{RUNNER}development.html": "capio/capio_developer",
    f"capio/d6/d91/{RUNNER}limitations.html": "capio/capio_limitations",
    f"capio/dd/d89/{RUNNER}configuration.html": "capio/capio_options",
    f"capio/dd/dc5/{RUNNER}citing.html": "capio/capio_citing",
    f"capio/de/da2/{RUNNER}usage.html": "capio/capio_running",
    "capiocl/index.html": "capiocl/capiocl_user",
    "capiocl/md_getting__started.html": "capiocl/capiocl_getting_started",
    "capiocl/md_language.html": "capiocl/capiocl_language",
    "capiocl/md_semantics.html": "capiocl/capiocl_semantics",
    "capiocl/md_syntax__v1.html": "capiocl/capiocl_syntax_v1",
    "capiocl/md_syntax__v1__1.html": "capiocl/capiocl_syntax_v1_1",
    "capiocl/md_syntax__v2.html": "capiocl/capiocl_syntax_v2",
    "capiocl/md_configuration.html": "capiocl/capiocl_configuration",
    "capiocl/md_programming.html": "capiocl/capiocl_programming",
    "pycapio/index.html": "pycapio/pycapio_user",
    "pycapio/installation.html": "pycapio/pycapio_installation",
    "pycapio/usage.html": "pycapio/pycapio_usage",
    "pycapio/api/pycapio.html": "pycapio/pycapio_reference",
    "pycapio/api/internals.html": "pycapio/pycapio_native",
    "pycapio/api/native.html": "pycapio/pycapio_native",
    "pycapio/cpp/index.html": "pycapio/pycapio_reference",
}
PAGE = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>CAPIO documentation</title>
<link rel="canonical" href="https://capio.hpc4ai.it{0}">
<meta http-equiv="refresh" content="0; url={0}">
</head>
<body><p>This page is now at <a href="{0}">capio.hpc4ai.it{0}</a>.</p></body>
</html>
"""


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    site = Path(sys.argv[1])
    for folder in ("capio", "capiocl", "pycapio"):
        shutil.rmtree(site / folder, ignore_errors=True)
    # docs/index.html is a page of the website, with the list of the components
    shutil.copytree(HTML, site / "docs", dirs_exist_ok=True)
    # the repositories link the pages without the folder of the component
    pages = {f"docs/{page.name}": f"{name}/{page.stem}" for name in ("capio", "capiocl", "pycapio", "calf")
             for page in (HTML / name).glob(f"{name}_[a-z]*.html") if (HTML / name / "nav.json").is_file()}
    for old, new in (pages | MOVED).items():
        if not (HTML / f"{new}.html").is_file():
            sys.exit(f"{old} leads to {new}.html, which the manual does not have")
        (site / old).parent.mkdir(parents=True, exist_ok=True)
        (site / old).write_text(PAGE.format(f"/docs/{new}.html"))


if __name__ == "__main__":
    main()
