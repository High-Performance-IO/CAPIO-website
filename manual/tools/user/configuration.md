# CAPIO configuration {#tools_configuration}

The CAPIO configuration tool creates and edits `capio.yaml`, the configuration file of `capio_server`. The options and their
limits come from the configuration class of the CAPIO server, which also writes the file.

- Each step covers one component of the server. Only the options that apply to the selected backend and discovery are shown.
- The less common options of a step are under **More options**, and **Search options** finds any option by name.
- **Summary** lists the options that differ from the defaults, and the resulting file.

Start the server with the file:

```bash
capio_server capio.yaml
```

Every option is described in [Server options](../../capio/user/options.md).
