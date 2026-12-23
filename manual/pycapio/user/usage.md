# Usage of PyCAPIO {#pycapio_usage}

[TOC]

PyCAPIO can inject transparent streaming at three levels of granularity.

## Global interception (CLI)

Invoke PyCAPIO from the command line to inject streaming across an entire
workflow step. The target script runs unmodified; every built-in I/O call it
makes against the CAPIO directory is intercepted.

```bash
pycapio --capio-dir ./dir --app-name app --workflow-name my_workflow my_step.py
```

The options are documented in pycapio.__main__. Any arguments
after the script path are forwarded verbatim to the script.

## Fine-grained interception (`CapioContext`)

For precise control over which regions are intercepted, use the
`pycapio.CapioContext` decorator. Only I/O performed *inside* the decorated
call is routed through CAPIO.

```python
from pycapio import CapioContext

@CapioContext(capio_dir=".", app_name="reader", workflow_name="example_workflow")
def read(path):
    with open(path, "r") as f:
        data = f.read()
        return data

# Only I/O within this function call is intercepted.
data = read("example.txt")
```

The decorator initialises CAPIO on first use, patches the built-in I/O callables
for the duration of the call, and restores the originals afterwards. See the
[source code reference](../developer/reference.md) for every parameter.

## Low-level internals

You can also drive CAPIO directly through its primitives to build custom I/O
modules that interface with the CAPIO server:

```python
from pycapio.internals import *
```

This imports the native functions and classes — `pycapio.internals.pycapio_open`,
the IO wrappers, the scandir iterator, and so on — described in
[Native layer](../developer/native.md).
