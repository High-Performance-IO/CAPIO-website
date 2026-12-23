# Describing the workflow {#pycapio_configuration}

[TOC]

A CAPIO-CL file says which step writes and reads each file, when a file is complete, and whether it can be read before
that. It is optional, but without it nothing can be read before the step that writes it has ended. This page is about
what the rules mean for Python code. The language is described in the [CAPIO-CL guide](../../capiocl/user/index.md):
[version 2.0](../../capiocl/user/syntax_v2.md), used here, or [1.0](../../capiocl/user/syntax_v1.md), in JSON.

## Give the file to the server

The *server* reads the file, when it starts:

```bash
export CAPIO_WORKFLOW_NAME=my_workflow
capio_server -o capiocl.config_path=workflow.yaml
```

`pycapio --capio-cl FILE` and the `capio_cl_configuration_file` parameter have an effect only in the process that starts
the server. If the server is already running, they are ignored without a message.

## The names must match

| In the CAPIO-CL file | In PyCAPIO |
|---|---|
| `name` | `--workflow-name`, `workflow_name` or `CAPIO_WORKFLOW_NAME`, the same in the server and in all the steps |
| `producers`, `consumers` | `--app-name`, `app_name` or `CAPIO_APP_NAME` of each step |
| The files of the `graph` | Paths **inside the CAPIO directory** |

`data.txt` and `/data.txt` in the CAPIO-CL file are both `CAPIO_DIR/data.txt`. With `--capio-dir shared`, write
`numbers.txt`, not `shared/numbers.txt`. A wrong file or application name is not an error: its
rule is not applied.

## When a consumer gets the data

Two rules decide it: `commit` says when the file is complete, and `mode` whether it can be read before that.
A producer writes 600 kB, closes the file, and ends two seconds later. A consumer that opens it early gets,
with the files in memory:

| `commit` | `mode` | First data | End of the file |
|---|---|---|---|
| `on_close` | `no_update` | As it is written | When the producer closes it |
| `on_close` | `update` | When the producer closes it | When the producer closes it |
| `on_termination` | `no_update` | As it is written | When the producer **process** ends |
| `on_termination` | `update` | When the producer **process** ends | When the producer **process** ends |
| Not in the CAPIO-CL file | | When the producer **process** ends | When the producer **process** ends |

An entry with a `streaming` section has `commit: on_termination` and `mode: no_update` unless it says otherwise. See
[Semantics](../../capiocl/user/semantics.md) for the other commit rules, `on_file` and `n_files`.

In Python code, mind that:

- **`on_close` needs a close.** Use `with open(...)`. A file that is never closed is complete when the process ends.
- **`on_close` counts the first close.** A step that opens the file again to append to it needs `on_close:N`, with the
  number of closes, or `on_termination`.
- **`on_termination` is about the process**, not the function under `CapioContext`: a program that does other work
  after the function keeps its consumers waiting.
- **`no_update` is a promise** that the producer does not change what it has written. Do not use it for a file whose
  beginning is rewritten at the end, as formats with a header or an index may do.
- **Data arrives in blocks.** In memory, a `no_update` consumer gets data when a whole line of the CAPIO cache is there,
  256 KiB by default, or when the file is complete. The producer of a small file, such as a log, seems silent until
  then.

## Files that do not exist

In a normal program, opening a missing file is an error. In a workflow it usually means that the other step has not
written it yet, so CAPIO waits:

| Call on a missing file | Step declared as a producer of the file | Any other step |
|---|---|---|
| `open`, `os.stat` | `FileNotFoundError` | Waits until the file exists |
| `os.path.exists`, `Path.exists` | `False` | Waits until the file exists |
| `os.listdir` of the directory, `os.unlink` | Do not wait | Do not wait |

> [!IMPORTANT]
> Code such as `if not os.path.exists(path):` waits forever if no other step creates the file. Declare the step as a
> producer of such files, for example with a pattern for its temporary files.

In the [`fs` variant](variants.md), `os.path.exists` waits only for the files that the CAPIO-CL file names.

## Files that CAPIO must ignore

`exclude: true` leaves a file to the file system, also inside the CAPIO directory. It is the way to read an input that
is already there:

```yaml
# exclude.yaml
version: "2.0"
name: pycapio_guide_exclude
graph:
  - input.txt:
      exclude: true
  - result.txt:
      type: file
      producers: [step]
```

It is simpler to keep the inputs of the workflow outside the CAPIO directory.

## A directory of files

A producer may write many files, whose names the consumer does not know. The consumer lists the directory:

```yaml
# parts.yaml
version: "2.0"
name: pycapio_guide_parts
graph:
  - parts:
      type: dir
      producers: [split]
      consumers: [merge]
      streaming:
        commit: on_termination
        mode: no_update
  - parts/*:
      type: file
      producers: [split]
      consumers: [merge]
      streaming:
        commit: on_close
        mode: no_update
```

```python
# split.py
import os
import time

os.makedirs("shared/parts")
for i in range(3):
    with open(f"shared/parts/{i}.txt", "w") as f:
        f.write(f"part {i}")
    time.sleep(1)
```

```python
# merge.py
import os
import time

start = time.time()
for entry in os.scandir("shared/parts"):
    with open(entry.path) as f:
        print(entry.name, f.read(), f"after {time.time() - start:.0f} s", flush=True)
```

With the files in memory, `os.scandir` gives each file when it is created, and ends when the producer does. If both steps start together:

```text
0.txt part 0 after 0 s
1.txt part 1 after 1 s
2.txt part 2 after 2 s
```

Use `os.scandir` for this: `os.listdir` and `glob.glob` return only when the list is complete.

> [!WARNING]
> - In memory, a `no_update` directory must use `commit: on_termination`. With `on_close` or `n_files`, the CAPIO that
>   PyCAPIO is built on never ends the list, and the consumer waits forever. `n_files` with `mode: update` works.
> - In the `fs` variant, use `commit: n_files` with the number of files. With the other rules, a consumer that starts
>   early gets only the files that are there at that moment. Skip the names that begin with a dot: they can be the
>   `.NAME.commit` files of CAPIO.
