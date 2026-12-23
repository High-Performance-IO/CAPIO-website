# Command line tool {#capiocl_utils}

`capiocl-utils` checks and upgrades CAPIO-CL documents. It is built with `-DBUILD_UTILS=ON`.

```bash
capiocl-utils validate workflow.json
capiocl-utils upgrade workflow.json -o workflow.yaml
```

- `validate` checks a document against each supported version, and prints the reason when it is not valid. It exits with 0
  if the document is valid for at least one version, 1 if it is valid for none, and 2 if it cannot be read.
- `upgrade` writes the document in the latest version, as YAML. The default output is `<name>_2.0.yaml` next to the input. A
  document that is already at the latest version is not changed.
