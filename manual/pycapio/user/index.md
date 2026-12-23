# PyCAPIO user guide {#pycapio_user}

**PyCAPIO** runs the steps of a file-based Python workflow at the same time, and streams the files between them, without
changing how the steps read and write.

In a workflow, one step usually writes files and ends, and only then the next one starts. With PyCAPIO both start
together: the second step opens a file that does not exist yet, waits for it, and reads the data while the first step is
still writing. The code keeps using `open`, `pathlib` or `os`. PyCAPIO replaces these functions of Python with versions
that send the files of one directory, the **CAPIO directory**, to [CAPIO](../../capio/user/index.md), and leave every
other file alone.

## At a glance

```python
from pycapio import CapioContext

@CapioContext(capio_dir="shared", app_name="reader", workflow_name="my_workflow")
def read(path):
    with open(path) as f:
        return f.read()

data = read("shared/example.txt")   # waits until another step has written the file
```

The same without a change to the code, for a whole script:

```bash
pycapio --capio-dir shared --app-name reader --workflow-name my_workflow reader.py
```

## When to use it

| Your workflow | Use |
|---|---|
| Python steps that exchange files with `open`, `pathlib`, `os`, `json`, `csv`, `pickle`... | PyCAPIO |
| Steps that read and write in compiled code: HDF5, Parquet, C or Fortran programs | [CAPIO with `LD_PRELOAD`](../../capio/user/running.md) |
| Steps that exchange data in memory, in one process | Neither: there are no files to stream |

It helps when a consumer can start on the first part of the data. If a step needs its whole input before it does
anything, it still waits for the end of the previous one.

## The pages

1. @subpage pycapio_installation "Installation": requirements, the package, and the development version.
2. @subpage pycapio_first_workflow "A first workflow": a producer and a consumer, from start to end.
3. @subpage pycapio_usage "Running code under PyCAPIO": the launcher, `CapioContext`, `pycapio_init` and their options.
4. @subpage pycapio_configuration "Describing the workflow": the CAPIO-CL file, and what its rules mean for Python code.
5. @subpage pycapio_variants "The two variants": files in memory, or on the file system.
6. @subpage pycapio_server "The server": who starts and stops it, its options and its output.
7. @subpage pycapio_processes "Processes, threads and MPI".
8. @subpage pycapio_compatibility "What works under PyCAPIO": Python functions, the standard library, NumPy and pandas.
9. @subpage pycapio_troubleshooting "Errors, troubleshooting and known limits".

New to CAPIO? Read [A first workflow](first_workflow.md), then [Describing the workflow](configuration.md).
