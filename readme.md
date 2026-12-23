# CAPIO website

This repository contains the code that documents the CAPIO middleware, built with
[Material for MkDocs](https://squidfunk.github.io/mkdocs-material/). 


## Requirements

```bash
pip install -r requirements.txt
```

This installs Material for MkDocs (which pulls in MkDocs itself).

## Edit & preview locally

```bash
mkdocs serve     # live-reload preview at http://127.0.0.1:8000
```

The page reloads automatically as you save your Markdown.

- **Landing page** — `content/index.md`. Text and buttons are plain Markdown;
  the showcase / partners / team blocks are Material
  [grid cards](https://squidfunk.github.io/mkdocs-material/reference/grids/);
  the integrations are Material
  [content tabs](https://squidfunk.github.io/mkdocs-material/reference/content-tabs/).
  To add a team member, copy a card block in the `## Team` section and update
  the photo, name, role and link. Drop new images into
  `content/assets/images/`. Hero / avatar / partner styling lives in
  `content/stylesheets/extra.css`.
- **Documentation** — the manual is in `manual/` of the
  [capio-tools](https://github.com/High-Performance-IO/capio-tools) repository,
  which publishes it in `/docs/`. Here, `nav:` in `mkdocs.yml` lists the entries
  of the "Documentation" drop-down.


## Build

```bash
mkdocs build --strict
```

`--strict` fails the build on broken links. The output goes to `site/`, which
contains the landing page (`/`) and the schema
(`/schema/`) all together.

## Deployment

Pushing to `main` triggers `.github/workflows/deploy.yml`, which installs the
dependencies, runs `mkdocs build --strict`, and uploads the single `site/`
folder to the web root of `capio.hpc4ai.it`.
