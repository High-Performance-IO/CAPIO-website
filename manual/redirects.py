#!/usr/bin/env python3
"""Adds the manual to the website: in docs/, with pages at the old addresses that lead to it.

  manual/redirects.py <folder of the website>      after manual/build.py
"""

import shutil
import sys
from pathlib import Path

HTML = Path(__file__).resolve().parent.parent / "target" / "manual" / "html"
RUNNER = "md__2home_2runner_2work_2capio_2capio_2docs_2"
# The addresses of the sites that each component had, and the pages that replace them
MOVED = {
    "docs/middleware/index.html": "capio_user",
    "docs/middleware/posix/index.html": "capio_system_calls",
    "docs/middleware/server/index.html": "capio_new_backend",
    "docs/coord-language/index.html": "capiocl_user",
    "capio/index.html": "capio_user",
    f"capio/d4/d09/{RUNNER}installation.html": "capio_installation",
    f"capio/d4/dbb/{RUNNER}development.html": "capio_developer",
    f"capio/d6/d91/{RUNNER}limitations.html": "capio_limitations",
    f"capio/dd/d89/{RUNNER}configuration.html": "capio_options",
    f"capio/dd/dc5/{RUNNER}citing.html": "capio_citing",
    f"capio/de/da2/{RUNNER}usage.html": "capio_running",
    "capiocl/index.html": "capiocl_user",
    "capiocl/md_getting__started.html": "capiocl_getting_started",
    "capiocl/md_language.html": "capiocl_language",
    "capiocl/md_semantics.html": "capiocl_semantics",
    "capiocl/md_syntax__v1.html": "capiocl_syntax_v1",
    "capiocl/md_syntax__v1__1.html": "capiocl_syntax_v1_1",
    "capiocl/md_syntax__v2.html": "capiocl_syntax_v2",
    "capiocl/md_configuration.html": "capiocl_configuration",
    "capiocl/md_programming.html": "capiocl_programming",
    "pycapio/index.html": "pycapio_user",
    "pycapio/installation.html": "pycapio_installation",
    "pycapio/usage.html": "pycapio_usage",
    "pycapio/api/pycapio.html": "pycapio_reference",
    "pycapio/api/internals.html": "pycapio_native",
    "pycapio/api/native.html": "pycapio_native",
    "pycapio/cpp/index.html": "pycapio_reference",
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
    for folder in ("docs", "capio", "capiocl", "pycapio"):
        shutil.rmtree(site / folder, ignore_errors=True)
    shutil.copytree(HTML, site / "docs")
    for old, new in MOVED.items():
        if not (HTML / f"{new}.html").is_file():
            sys.exit(f"{old} leads to {new}.html, which the manual does not have")
        (site / old).parent.mkdir(parents=True, exist_ok=True)
        (site / old).write_text(PAGE.format(f"/docs/{new}.html"))


if __name__ == "__main__":
    main()
