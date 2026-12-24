# Manual

The manual documents CAPIO, CAPIO-CL, PyCAPIO and CALF. Each component has its own, with its own source code reference. Its
pages are in `manual/<component>`, with a `user` and a `developer` guide. The reference is extracted by Doxygen from the
comments of the component, which stay in its repository. capio-tools itself is documented here, in `docs/`.

A page links another component with the path of its page, such as `../../capiocl/user/semantics.md`.

## Two versions

- The manual of the **latest release** of a component is in `<component>/`.
- The manual of its **development version**, the main branch, is in `master/<component>/`.

The pages of the working tree describe the development version. `components.toml` records, for each component, its latest
release and the commit of capio-tools whose pages describe it (`release_pages`).

## Changing the documentation

A change of behaviour of a component is documented by a pull request to capio-tools, which edits the pages in
`manual/<component>`. The pull request of the component links it in its description. The CI of the components gives a
warning when the code changes without the link, and never fails for it; the label `no-docs` removes the warning.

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

A warning of Doxygen on a page fails the build. The comments of the sources are checked by the CI of each component, with
`manual/build.py check <component> <folder>`. Python 3.11, git, CMake and a C++17 compiler are required.

## Publication

The manual is part of the website, whose source is in
[`website/`](https://github.com/High-Performance-IO/capio-tools/tree/master/website). The **Website** workflow builds both when
they change, and every night to find out whether a change of a component breaks the manual. The former addresses of the
documentation lead to the new pages (`manual/redirects.py`). The website is published by hand:

```bash
gh workflow run website.yml
```

`cargo build` builds the manual if it is missing or older than its pages, and puts it in the program. If that fails, it prints
a warning and the **Manual** entry leads to the website. `CAPIO_MANUAL_DIR` gives the directory of a manual that is built
already; if it is empty, the program has no manual.
