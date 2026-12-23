# Errors, troubleshooting and known limits {#pycapio_troubleshooting}

[TOC]

## Errors

A failure of the I/O raises the usual exceptions of Python: `FileNotFoundError`, `FileExistsError`, or another `OSError`.
A call that the variant does not support raises `NotImplementedError`. `PyCAPIOException` is about CAPIO itself:

```python
from pycapio.internals import PyCAPIOException
```

| Message | What to do |
|---|---|
| `Could not locate the capio_server executable` | Activate the virtual environment, or give `server_exec_path` |
| `The CAPIO server exited while starting` | The reason is in the output of the server, above: an error in the CAPIO-CL file, for example |
| `The CAPIO server of workflow W is not ready after 10 seconds` | Give more time with `await_server_timeout_seconds`, or start [the server](server.md) by hand |
| `CAPIO_DIR=... is not a directory` | The `fs` variant needs a directory that exists |
| `Unknown CAPIO variant` | It is `memory` or `fs` |
| `This process already uses the ... variant` | [One variant for each process](variants.md#rules-for-both) |
| `... is ignored: this process already uses CAPIO with ...` | A second `CapioContext` with [other names](usage.md#capiocontext) |
| `... cannot change them. Use another process` | [One directory, workflow and name for each process](processes.md) |

## A step waits forever

This is the most common problem. CAPIO waits for data that another step should produce, and nobody does:

1. **Is the server still there?** `pgrep -af capio_server`. If a step started it, it ended when no step was
   running: start it [yourself](server.md).
2. **Did the producer end, or crash?** With `on_termination`, its files are complete only when the process ends.
3. **Do the names match?** The workflow, the application names, and the file names from the CAPIO directory: see
   [The names must match](configuration.md#the-names-must-match).
4. **Does the step test if a file exists?** `os.path.exists` on a missing file
   [waits](configuration.md#files-that-do-not-exist), unless the step is a producer of the file.
5. **Was the file there before the workflow?** See [Files that are already there](variants.md#files-that-are-already-there).
6. **Does the producer write with a library in compiled code?** See [What works](compatibility.md).
7. **Does it list a directory?** See [A directory of files](configuration.md#a-directory-of-files).
8. **Did a server crash before?** Remove [what it left](server.md#after-a-crash).

To find the line where a Python step waits, put this at its start. It prints the stack after 60 seconds:

```python
import faulthandler
faulthandler.dump_traceback_later(60)
```

If a step still waits when you stop the server, the server may not end either. End the step first, and then use `kill -9`
on the server if it is still there, and remove [its shared memory](server.md#after-a-crash).

## Other problems

| What you see | Why |
|---|---|
| The consumer gets all the data at the end | No CAPIO-CL file, `mode: update`, or a producer that writes less than [256 KiB](configuration.md#when-a-consumer-gets-the-data) |
| `--capio-cl` has no effect | A server was already running: give the file [to the server](configuration.md#give-the-file-to-the-server) |
| The names given to `CapioContext` have no effect | The [variables](usage.md#environment-variables) `CAPIO_*` are set, or it is not the first context of the process |
| Files appear in the real directory with the `memory` variant | Something [does not go through CAPIO](compatibility.md) |
| A function in a context is not intercepted | It is a generator, a coroutine, or was [imported by name](usage.md#capiocontext) before |
| `shm canary flag already exists` | Two servers with one workflow name. The second one stops |
| A command with a pipe does not end | A server that is still running [keeps its output open](server.md#keep-a-server-that-pycapio-started) |

## Known limits

- Linux only.
- One CAPIO directory, workflow, application name and variant for each process.
- Two workflows at the same time with the `fs` variant need
  [different file names, or their own port](variants.md#workflows-that-run-at-the-same-time).
- With the files in memory, everything that the workflow writes has to fit in memory.
- A `no_update` directory in memory needs [`on_termination`](configuration.md#a-directory-of-files).
- Only I/O in Python is intercepted, with the differences in [What works under PyCAPIO](compatibility.md).
- Paths that reach the CAPIO directory through a symbolic link, and the other
  [limits of CAPIO](../../capio/user/limitations.md), apply here too.

Report a problem in the [issues of PyCAPIO](https://github.com/High-Performance-IO/PyCAPIO/issues), with the variant,
the CAPIO-CL file, and the output of the server.
