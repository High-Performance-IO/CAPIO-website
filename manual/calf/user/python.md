# Python bindings {#calf_python}

The Python package exposes the JSON-backed `StlLogger` and the human-readable
`StdoutLogger`.

Install a published release:

```bash
python -m pip install capio-calf
```

Install from the repository for development:

```bash
python -m pip install -e .
```

Use `calf.Logger`, an alias for `calf.StlLogger`, as a context manager so its
scope closes deterministically:

```python
import calf

with calf.Logger("processing request") as logger:
    logger.log("reading input")
    logger.log("request complete")
    print(logger.log_file_name)
```

CALF detects the current Python function as the invoker. At module scope it
uses the script name, and in an interactive session it uses `python`. The
constructor accepts `invoker`, `file`, `line`, and `tid` overrides. If `tid` is
omitted, CALF uses the current thread ID. `close()` can be used without a
context manager, and `get_log_file_name()` returns the output path.

Configure stdout logging through `StdoutLoggerOptions`:

```python
import calf

options = calf.StdoutLogger.get_options()
options.workflow_name = "example"
options.color = calf.CLI_LEVEL_INFO
options.print_header = True
options.use_color = True
calf.StdoutLogger.set_options(options)

with calf.StdoutLogger("starting") as logger:
    logger.log("working")

calf.StdoutLogger.print("finished")
```

Available colors are `CLI_LEVEL_RESET`, `CLI_LEVEL_STATUS`, `CLI_LEVEL_INFO`,
`CLI_LEVEL_WARNING`, and `CLI_LEVEL_ERROR`.
