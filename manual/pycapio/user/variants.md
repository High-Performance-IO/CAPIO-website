# The two variants {#pycapio_variants}

[TOC]

The files of the CAPIO directory can be in two places:

| | `memory` (default) | `fs` |
|---|---|---|
| Where the files are | In the memory of the CAPIO server | In the CAPIO directory, on disk |
| The CAPIO directory | Does not have to exist | Must exist |
| After the end of the server | The files are lost | The files are there |
| Files already in the directory | Ignored | Visible, but see [below](#files-that-are-already-there) |
| Programs and libraries that do not use CAPIO | Do not see the files | Can read them, without waiting |
| Limit on the size | The memory of the machine | The disk |

Choose it with `--variant` or the `variant` parameter:

```bash
pycapio --variant fs --capio-dir shared --app-name writer --workflow-name my_workflow writer.py
```

```python
@CapioContext(variant="fs", capio_dir="shared", app_name="writer", workflow_name="my_workflow")
```

## Which one

Use `memory` for intermediate files that nobody needs after the workflow, and that fit in memory: nothing is written to
disk.

Use `fs` when:

- the files are the result of the workflow, or are too large for the memory;
- a step uses a library that opens files [in compiled code](compatibility.md), or a memory map;
- you want to look at the files while the workflow runs.

## Rules for both

- **All the steps of a workflow use the same variant.** The server refuses a step with the other one, and CAPIO ends
  that process, with the message `the two cannot be mixed in a workflow`. Its advice to fix `LD_PRELOAD` is for CAPIO
  without PyCAPIO: fix `--variant` instead.
- **A process uses one variant.** A second `CapioContext` with another one raises `PyCAPIOException`.
- With `fs` on several nodes, the directory must be on a file system that they share. See
  [Streaming through the file system](../../capio/user/fs_streaming.md).

## Keep a result of the memory variant

Copy it out of the CAPIO directory before the server ends:

```python
# keep.py
import shutil

with open("shared/result.txt", "w") as f:
    f.write("42\n")

shutil.copyfile("shared/result.txt", "result.txt")
```

`os.rename` cannot do it: with the files in memory, a rename into or out of the CAPIO directory fails with
`OSError: [Errno 18] Invalid cross-device link`, as between two disks.

## Files that are already there

The CAPIO directory is made for the files that the workflow creates. Keep the inputs in another directory: they are read
as usual, without CAPIO.

A file that is in the CAPIO directory before the workflow starts is ignored by the `memory` variant, so opening it waits
for a step to create it. With `fs`, `os.path.exists` and `os.listdir` see it, but `open` in a step that is not its
producer still waits for a producer to complete it. In both variants,
[`exclude: true`](configuration.md#files-that-capio-must-ignore) makes such a file readable.

For the same reason, empty the directory before you run a workflow again with `fs`: CAPIO leaves there the files of the
last run, and its `.NAME.commit` files, which say that they are complete.

## Workflows that run at the same time

> [!WARNING]
> With the `fs` variant, the servers tell each other which files are complete by multicast, without the name of the
> workflow. If two workflows that run at the same time on one network use the same file name in their CAPIO directories,
> one may treat the unfinished file of the other as complete, and its readers get less data **without an error**.
>
> Use different file names, or start the servers of each workflow by hand with their own port:
> `-o capiocl.monitor.mcast.commit.port=PORT`.
