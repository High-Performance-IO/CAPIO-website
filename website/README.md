# CAPIO website

The source of <https://capio.hpc4ai.it>, built with
[Material for MkDocs](https://squidfunk.github.io/mkdocs-material/). The manual, in `/docs/`, is built from
[`manual/`](../manual/index.md) and added to it.

## Preview

```bash
pip install -r website/requirements.txt
mkdocs serve -f website/mkdocs.yml     # http://127.0.0.1:8000, without the manual
```

The whole website, with the manual:

```bash
manual/build.py
mkdocs build --strict -f website/mkdocs.yml -d ../target/website
manual/redirects.py target/website
python3 -m http.server -d target/website
```

## Content

- **Home page**: `content/index.md`. To add a team member, copy a card of the `## Team` section and change the photo, the
  name, the role and the link. Images are in `content/assets/images/`.
- **Look**: `content/stylesheets/extra.css`, with the colours of the page of capio-tools (`src/page/style.css`). The icons of
  the components are links to those of the page, in `src/page/icons`.
- **Documentation menu**: `nav` in `mkdocs.yml`.
- **CAPIO-CL schemas**: `content/schema/`.

## Publication

The **Website** workflow builds the website at each change. It is published by hand:

```bash
gh workflow run website.yml
```

This needs the secret `WEBSITE_DEPLOY_KEY`, the SSH key of the server.
