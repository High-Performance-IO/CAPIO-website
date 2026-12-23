# Native layer {#pycapio_native}

Several names exported from `pycapio.internals` (and re-exported at the top level)
are implemented in C++ and exposed to Python through pybind11 — the compiled
`pycapio._pycapio` extension. The table below maps each Python name to the C++
entity that implements it; the links lead to the source code reference.

| Python name              | C++ entity                  | Reference |
| ------------------------ | --------------------------- | --------- |
| `PyCapioTextIOWrapper`   | `IOWrapper<IOMode::Text>`   | IOWrapper |
| `PyCapioBinaryIOWrapper` | `IOWrapper<IOMode::Binary>` | IOWrapper |
| `PyCapioPath`            | `OsPath`                    | OsPath |
| `DirEntry`               | `CapioDirEntry`             | CapioDirEntry |
| `PyCapioScandirWrapper`  | `ScandirIteratorWrapper`    | ScandirIteratorWrapper |
| `PyCAPIOException`        | `PyCapioException`          | PyCapioException |

| Python function                       | C++ function          | Reference |
| ------------------------------------- | --------------------- | --------- |
| `pycapio_init`                        | `libcapio_init`       | libcapio_init |
| `pycapio_teardown`                    | `libcapio_teardown`   | libcapio_teardown |
| `pycapio_open`                        | `libcapio_open`       | libcapio_open |
| `pycapio_mkdir`                       | `libcapio_mkdir`      | libcapio_mkdir |

## Behaviour summary

**IO wrappers.** `PyCapioTextIOWrapper` and `PyCapioBinaryIOWrapper` are the
`Text` and `Binary` instantiations of the same `IOWrapper` class template. They
implement the file-object protocol (`read`, `readline`, `readlines`, `write`,
`writelines`, `seek`, `flush`, `close`, iteration and context-manager support)
on top of a CAPIO file descriptor. Text wrappers return `str`; binary wrappers
return `bytes`.

**`PyCapioPath`.** A drop-in replacement for `os.path` whose queries are
answered by CAPIO for paths inside the CAPIO directory, installed in place of
`os.path` while a `CapioContext` is active.

**Directory scanning.** `PyCapioScandirWrapper` iterates a CAPIO directory and
yields `DirEntry` objects, mirroring `os.scandir` and `os.DirEntry`.
