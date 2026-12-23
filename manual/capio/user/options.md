# Server options {#capio_options}

[TOC]

```
capio_server [CONFIG.yaml] [-o KEY=VALUE]... [--genconf] [--print-config] [--print-config-json]
```

Each setting has a key (`capio.cache.lines`). Its value comes, from lowest to highest priority, from the built-in
default, the environment variable that names it below, `CONFIG.yaml`, and `-o KEY=VALUE`. A YAML file may nest the names
(`capio:` / `cache:` / `lines: 20`) or write them dotted. The settings of a backend or of a discovery service are a list
under `config`, one item per name (`- mtcl:` holds `capio.backend.config.mtcl.*`). `capio_server --genconf > capio.yaml`
prints a template that documents every key with its default, and `capio_server CONFIG.yaml --print-config` the values a
server would run with (`--print-config-json` prints them as one JSON object, by key, in the development version). An
unknown `capio.*` key, a mistyped value or an out-of-range value stops the server at startup. An unknown `capiocl.*` key
is passed to CAPIO-CL, with a warning.

The options below are generated from the source code of the server.

<!-- options -->
