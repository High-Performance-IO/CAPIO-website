# PyCAPIO user guide {#pycapio_user}

**PyCAPIO** brings transparent data streaming to file-based Python workflows,
minimizing I/O bottlenecks without requiring code modifications. It works by
*monkey patching* Python's built-in I/O methods and classes, interfacing them
natively with the [CAPIO](https://github.com/High-Performance-IO/capio)
methodology.

When a workflow step runs under PyCAPIO, any access to a path inside the
configured **CAPIO directory** is routed through the CAPIO server instead of the
operating system, while all other I/O behaves exactly as it normally would.

1. @subpage pycapio_installation "Installation".
2. @subpage pycapio_usage "Usage": command line, `CapioContext`, internals, and the two variants of CAPIO.

## At a glance

```python
from pycapio import CapioContext

@CapioContext(capio_dir=".", app_name="reader", workflow_name="example_workflow")
def read(path):
    with open(path, "r") as f:
        return f.read()

# Only the I/O performed inside this call is intercepted by CAPIO.
data = read("example.txt")
```
