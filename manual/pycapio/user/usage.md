# Running code under PyCAPIO {#pycapio_usage}

[TOC]

There are three ways to run code under PyCAPIO:

| | What is intercepted | Changes to the code |
|---|---|---|
| [The launcher](#the-launcher), `pycapio` | A whole script | None |
| [`CapioContext`](#capiocontext) | The calls of one function | A decorator |
| [`pycapio.internals`](#the-native-functions) | Only the calls that you make | You call `pycapio_open`, `pycapio_read`... |

All of them need a CAPIO server, and start one if there is none for the workflow: see [The server](server.md).

## The launcher

```bash
pycapio [options] script [arguments of the script]
```

| Option | Default | Meaning |
|---|---|---|
| `--capio-dir DIR` | `.` | The CAPIO directory. Only the files below it go through CAPIO |
| `--workflow-name NAME` | `CAPIO` | Name of the workflow, the same for all its steps |
| `--app-name NAME` | `default_app` | Name of this step, as in the CAPIO-CL file |
| `--capio-cl FILE` | none | The CAPIO-CL file, if the launcher starts the server |
| `--variant memory\|fs` | `memory` | Where the files are: see [The two variants](variants.md) |

- The script is a file, a directory with a `__main__.py`, or the name of a module, such as `json.tool`.
- The options of the launcher go before the script. What follows the script is for the script.
- `__name__` is `"__main__"`, as with `python3 script.py`.
- The exit code is that of the script: `sys.exit(3)` gives 3.
- The launcher prints some lines that begin with `[[PyCAPIO]]` on the standard output.

> [!WARNING]
> When a script ends with an exception, the launcher prints only its message, without the traceback. It then tries the
> script again as a module, so a script such as `step.py` **runs a second time** before the launcher exits with 1. If
> that is a problem, catch the exceptions in the script and leave with `sys.exit`, which is not retried:

```python
# careful.py
import sys
import traceback

def main():
    raise ValueError("something is wrong")

if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
```

## CapioContext

`CapioContext` is a decorator. The I/O of the function goes through CAPIO, and that of the rest of the program does not:

```python
# context.py
import os
from pycapio import CapioContext

@CapioContext(capio_dir="shared", app_name="step", workflow_name="pycapio_guide_context")
def step():
    with open("shared/result.txt", "w") as f:
        f.write("done\n")
    print("inside:", os.listdir("shared"))

step()
print("outside:", os.path.exists("shared/result.txt"))
```

```text
inside: ['result.txt']
outside: False
```

All its parameters are optional, and are given by name:

| Parameter | Default | Meaning |
|---|---|---|
| `capio_dir` | `"."` | The CAPIO directory |
| `app_name` | `"default_app"` | Name of the step, as in the CAPIO-CL file |
| `workflow_name` | `"CAPIO"` | Name of the workflow, the same for all its steps |
| `variant` | `"memory"` | `"memory"` or `"fs"`: see [The two variants](variants.md) |
| `capio_cl_configuration_file` | `""` | The CAPIO-CL file, if this process starts the server |
| `server_exec_path` | `"capio_server"` | Name or path of the server, if this process starts it |
| `await_server_timeout_seconds` | `10` | How long to wait until the server is ready |
| `teardown_server` | `True` | Stop the server at the end of the process, if this process started it |
| `silent` | `True` | `False` prints the settings in use. The output of the server does not change |

What to know when you use it:

- **The connection lasts as long as the process.** The first call connects to CAPIO, and the end of the *process*
  disconnects, not the end of the function. A file with the rule `on_termination` is complete only then.
- **One identity for each process.** The first context that runs sets the directory, the names and the variant. A later
  context with another `variant` raises `PyCAPIOException`. Another `capio_dir`, `app_name` or `workflow_name` is
  **ignored** without a message.
- **Generators and coroutines are not intercepted.** Their body runs after the decorated call has returned. Decorate a
  normal function that consumes the generator, or that calls `asyncio.run`.
- **The functions are replaced for the whole process** during the call, so also for its other threads.
- **Names taken before the call keep the original function.** After `from os import listdir` at the top of the file,
  `listdir` is not intercepted, while `os.listdir` is. The launcher does not have this problem for the imports of the
  script, because it replaces the functions before it runs the script.

## Environment variables

`CAPIO_DIR`, `CAPIO_APP_NAME` and `CAPIO_WORKFLOW_NAME` **win over** the options of the launcher and the parameters of
`CapioContext` and `pycapio_init`. This is convenient to set the workflow once for all the steps, but a variable that is
left in the shell is easy to forget:

```bash
export CAPIO_WORKFLOW_NAME=my_workflow
pycapio --capio-dir shared --app-name reader reader.py
```

The other variables of CAPIO are in [Environment variables](../../capio/user/environment.md).

## The native functions

`pycapio.internals` has a function for each system call that CAPIO handles, with the name and the arguments of the one in
`os`. Use it to write your own I/O module. Nothing is replaced: only the calls that you make go through CAPIO.

```python
# native.py
import os
from pycapio.internals import *

pycapio_init(CAPIO_DIR="shared", CAPIO_APP_NAME="step", CAPIO_WORKFLOW_NAME="pycapio_guide_native")

fd = pycapio_open("shared/raw.bin", os.O_CREAT | os.O_WRONLY, 0o644)
pycapio_write(fd, b"hello")
pycapio_close(fd)

print(pycapio_variant(), pycapio_is_capio_path("shared/raw.bin"), pycapio_is_capio_path("/etc/hosts"))
print(pycapio_stat("shared/raw.bin").st_size)

pycapio_teardown(True)
```

```text
memory True False
5
```

`pycapio_init` connects to CAPIO. Its parameters are those of `CapioContext`, with other names:

| Parameter | Default |
|---|---|
| `CAPIO_DIR` | `"."` |
| `CAPIO_APP_NAME` | `"default_app"` |
| `CAPIO_WORKFLOW_NAME` | `"CAPIO"` |
| `capio_server_exec_path` | `"capio_server"` |
| `capio_cl_configuration_file` | `""` |
| `await_server_timeout_seconds` | `10` |
| `variant` | `"memory"` |

It returns the process number of the server that it started, or -1 if a server was already running. A second call with
other names or another variant raises `PyCAPIOException`. `pycapio_teardown(True)` disconnects, and stops the server
if this process started it. With `False`, the default, the server keeps running.

The functions raise `OSError` when they fail. The full list is in [Native layer](../developer/native.md), and in the
[source code reference](../developer/reference.md).
