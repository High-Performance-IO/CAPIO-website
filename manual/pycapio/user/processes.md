# Processes, threads and MPI {#pycapio_processes}

[TOC]

## One step, one process

A process has one CAPIO directory, one workflow name, one application name and one variant. A producer and a consumer that
run at the same time must be two processes. In one process, a consumer that waits for the data would stop the producer
too, and `on_termination` files would never be complete.

## multiprocessing

Decorate the function that each process runs. This works with the `fork`, `forkserver` and `spawn` start methods:

```python
# processes.py
import multiprocessing
from pycapio import CapioContext

WORKFLOW = "pycapio_guide_processes"

@CapioContext(capio_dir="shared", app_name="writer", workflow_name=WORKFLOW)
def write():
    with open("shared/data.txt", "w") as f:
        f.write("data\n")

@CapioContext(capio_dir="shared", app_name="reader", workflow_name=WORKFLOW)
def read():
    with open("shared/data.txt") as f:
        print("read", repr(f.read()))

if __name__ == "__main__":
    reader = multiprocessing.Process(target=read)
    writer = multiprocessing.Process(target=write)
    reader.start()
    writer.start()
    writer.join()
    reader.join()
```

Start [the server](server.md) before, so that it does not depend on which process ends first.

> [!WARNING]
> Workers that are created **inside** a context, by `multiprocessing` or `ProcessPoolExecutor`, are under PyCAPIO only
> with the `fork` start method. With `forkserver`, the default from Python 3.14 on Linux, and `spawn`, the workers are
> new interpreters: they read and write the real directory, without an error. The launcher has the same limit. Either
> ask for `fork`, or decorate the function that the workers run:

```python
# workers.py
import multiprocessing
import os
from concurrent.futures import ProcessPoolExecutor
from pycapio import CapioContext

def write_part(i):
    with open(f"shared/part-{i}", "w") as f:
        f.write(f"part {i}\n")

@CapioContext(capio_dir="shared", app_name="writer", workflow_name="pycapio_guide_workers")
def write_all():
    with ProcessPoolExecutor(2, mp_context=multiprocessing.get_context("fork")) as pool:
        list(pool.map(write_part, range(4)))
    print(sorted(os.listdir("shared")))

if __name__ == "__main__":
    write_all()
```

```text
['part-0', 'part-1', 'part-2', 'part-3']
```

## os.fork

A child made with `os.fork` inside a context is a new CAPIO client of the same step, and inherits the open CAPIO files.
With the files in memory, parent and child do not share the position in the file, as they would on a file system: if both
write to a file opened before the fork, they overwrite each other. Open the file in only one of them.

## Threads

Threads can use CAPIO files, in a `ThreadPoolExecutor` for example. They share one CAPIO client: while one of them waits
for data, the CAPIO calls of the others wait too. So:

- several threads that write, or that read files that are complete, work;
- a thread that waits for a file that another thread of the same process has to write never ends.

## MPI

Start each rank with the launcher. All the ranks are one step, with one application name:

```python
# ranks.py
from mpi4py import MPI

rank = MPI.COMM_WORLD.rank
with open(f"shared/rank-{rank}.txt", "w") as f:
    f.write(f"{rank}\n")
```

```bash
mpirun -n 4 pycapio --capio-dir shared --app-name simulation --workflow-name pycapio_guide_mpi ranks.py
```

Start the server before, not from the ranks. On several nodes, there must be a server on each: see
[Multiple nodes](../../capio/user/backends.md). Only Python I/O is intercepted: MPI-IO is not.

A file that several ranks write is closed once by each: use `on_close:N`, or `on_termination`.

## Other programs

A program that you start with `subprocess` is not under PyCAPIO. With `fs` it can read the files of the CAPIO directory,
without waiting for them. With `memory` it does not find them. To run it as a step of the workflow, use
[CAPIO with `LD_PRELOAD`](../../capio/user/running.md). See also the limits of
[subprocess in a context](compatibility.md#other-modules).
