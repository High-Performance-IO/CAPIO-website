# Manual {#tools_manual}

[TOC]

This manual documents every CAPIO component. Its pages are in `manual/` of the
[capio-tools](https://github.com/High-Performance-IO/capio-tools) repository, in one directory for each component, with a
`user` and a `developer` guide. The source code reference is extracted by Doxygen from the comments of each component, which
stay in its repository.

## Two versions

- The manual of the **latest releases** describes the last release of each component. It is the one at
  <https://capio.hpc4ai.it/docs/>.
- The manual of the **development version** describes the main branch of each component. It is in `docs/master/`.

The pages of the working tree describe the development version. `components.toml` records, for each component, its latest
release and the commit of capio-tools whose pages describe it (`release_pages`).

## Changing the documentation

A change of behaviour of a component is documented by a pull request to capio-tools, which edits the pages in
`manual/<component>`. The pull request of the component links it in its description.

The menu follows the `@subpage` entries of the `index.md` of each guide: a new page is added there. The page of the server
options is generated from the source code of the server and is not edited.

## Release of a component

After a release, in `components.toml`:

1. Set `release` to the new tag.
2. Set `release_pages` to the last commit of capio-tools whose pages describe that release and no later change.

## Build

```bash
manual/build.py            # both manuals, in target/manual/html
manual/build.py master     # the development version only
CAPIO_SOURCE_DIR=~/capio manual/build.py master   # with a local copy of a component
```

Any warning of Doxygen fails the build. Python 3.11, git, CMake and a C++17 compiler are required.

The program contains the manual when it is built with `CAPIO_MANUAL_DIR` set to the directory of the HTML files, as the
releases are. Otherwise the **Manual** entry of its menu opens the website.
