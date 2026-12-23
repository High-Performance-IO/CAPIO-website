# Environment variables {#capio_environment}

[TOC]

## Server and application

- `CAPIO_WORKFLOW_NAME`: Must match the `"name"` field of the configuration file (default `CAPIO`).
- `CAPIO_CACHE_LINES`: Number of cache lines between application and server (default: 10).
- `CAPIO_CACHE_LINE_SIZE`: Size of a cache line, in bytes (default: 256KB).
- `CALF_LOG_DIR`: Directory for log files (default: `./capio_logs`). Needs `CAPIO_LOG`.
- `CALF_LOG_PREFIX`: Log file name prefix. Needs `CAPIO_LOG`.

## Server only

- `CAPIO_METADATA_DIR`: Counters of `on_close:N`, shared by the servers (default: the directory of `capio.root`).
- `CAPIO_FILE_INIT_SIZE`: Bytes preallocated for each new file (default: 4GB).
- `CAPIO_PREFETCH_DATA_SIZE`: If set, data transfers between servers are at least this many bytes.
- `CAPIO_TAILNET_AUTHKEY`: Pre-auth key of the `tailnet` backend (see [Tailnet](backends.md#tailnet)).
- `CAPIO_CONTROL_TOKEN`: Token of the [control service](control.md). Needed when it listens on the network.
- `CAPIO_MTCL_ADVERTISE_HOST`: Address the other servers use to reach this one with the `mtcl` backend (default: the
  hostname). See [Backends](backends.md).

## Application only

- `CAPIO_DIR`: CAPIO mount point of the application, the `/` of the server.
- `CAPIO_APP_NAME`: Must match the `"name"` of the step in the configuration `IO_Graph` (default `default_app`).
