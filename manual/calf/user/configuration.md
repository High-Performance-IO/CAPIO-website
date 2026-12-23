# Configuration of CALF {#calf_configuration}

## CMake options

| Option | Default | Description |
|---|---:|---|
| `CALF_LOG` | `ON` | Enables logging macros globally; when disabled, they are no-ops. |
| `CALF_PROTOBUF` | `ON` | Builds Perfetto support and the `calf::protobuf` target. |
| `CALF_PROTOBUF_FETCH` | `ON` | Downloads Protobuf when an installation with `protoc` is unavailable. |
| `CALF_PROTOBUF_FORCE_FETCH` | `OFF` | Downloads and uses Protobuf even when it is installed. |
| `CALF_PROTOBUF_REGENERATE` | `OFF` | Adds the `calf_regenerate_protobuf` source regeneration target. |
| `CALF_TESTS` | `OFF` | Builds and registers the C++ test suites. |
| `CALF_PYTHON_TESTS` | Value of `CALF_TESTS` | Builds the Python extension and registers binding tests. |
| `CALF_BUILD_PYTHON_BINDINGS` | `OFF` | Builds and installs the private `calf._py_calf` extension. |
| `CALF_DEFAULT_COMPONENT_NAME` | `calf` | Sets the default component used in paths and CLI headers. |
| `CALF_DEFAULT_LOG_DIR_NAME` | `./calf_logs` | Sets the log root used when `CALF_LOG_DIR` is unset. |

Pass options during configuration with `-D<option>=<value>`:

```bash
# Build C++ and Python tests.
cmake -S . -B build -DCALF_TESTS=ON

# Build only C++ tests.
cmake -S . -B build -DCALF_TESTS=ON -DCALF_PYTHON_TESTS=OFF

# Build without protobuf and use JSON as the automatic format.
cmake -S . -B build -DCALF_PROTOBUF=OFF

# Override compiled-in output defaults.
cmake -S . -B build \
  -DCALF_DEFAULT_COMPONENT_NAME=my_component \
  -DCALF_DEFAULT_LOG_DIR_NAME=/var/log/calf
```

For individual targets, `calf_set_component(target name)` and
`calf_set_default_log_dir(target path)` override the compiled-in defaults.

## Environment variables

| Variable | Description | Default |
|---|---|---|
| `CALF_LOG_DIR` | Root directory for Perfetto and JSON output. | `./calf_logs` |
| `CALF_LOG_PREFIX` | Prefix for per-thread JSON filenames; ignored by Perfetto. | `stl_` or `syscall_` |

Environment variables are read by the process at runtime and override the
compiled-in output directory and JSON prefix.
