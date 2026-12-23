# What works under PyCAPIO {#pycapio_compatibility}

[TOC]

PyCAPIO replaces `open` and functions of `os`. What is written in Python on top of them mostly works. What opens files in
compiled code does not go through CAPIO.

> [!WARNING]
> Code that does not go through CAPIO often gives **no error**: with the files in memory, it reads and writes the real
> directory of the same name, if there is one, and the other steps do not see its files. If a file does not arrive, look
> for it on disk. When in doubt, use the [`fs` variant](variants.md), which has fewer such limits.

The tables come from tests of the development version with Python 3.14, NumPy 2.5 and pandas 3.1. Some of the tests of the standard library
were repeated with Python 3.10 and 3.12.

## Built-in functions and os

| Function | Works? |
|---|---|
| `open`, `io.open` | Yes, with the [differences below](#file-objects) |
| `os.open`, `read`, `write`, `lseek`, `close`, `dup`, `fstat`, `fsync` | Yes |
| `os.stat`, `access`, `chmod`, `rename`, `replace`, `remove`, `mkdir`, `makedirs`, `rmdir` | Yes |
| `os.listdir`, `scandir`, `walk`, `chdir`, `getcwd`, and `os.path` | Yes |
| `os.pread`, `preadv` | `fs` only: `NotImplementedError` in memory |
| `os.rename` into or out of the CAPIO directory | `fs` only: `OSError` (`EXDEV`) in memory |
| `os.utime`, `link`, `symlink`, `truncate`, `ftruncate`, and `mmap` | `fs` only. In memory they fail, or act on the real directory |

In memory, leave the CAPIO directory with an absolute path: `os.chdir("..")` may bring you to another directory.

## File objects

The files that `open` returns inside the CAPIO directory have `read`, `readline`, `readlines`, `write`, `writelines`,
`seek`, `tell`, `flush`, `close`, `fileno`, `name` and `mode`, and work in a `for` and in a `with`. They are not the
objects of `io`, and differ in this:

| Difference | Do this instead |
|---|---|
| Text is always UTF-8. `encoding`, `errors`, `newline` and `buffering` are ignored | `open(path, "rb").read().decode("latin-1")` |
| `\r\n` is not converted to `\n` when reading text | Remove it yourself |
| Binary files write only `bytes`, not `bytearray` or `memoryview` | `f.write(bytes(data))` |
| `f.closed` is a method, so `if f.closed:` is always true | `f.closed()` |
| `write` on a text file returns bytes, not characters. `seek` and `tell` are in bytes | |
| No `readable`, `seekable`, `writable`, `truncate`, `readinto`, `read1`, `isatty`, `encoding`, `buffer` | Go through `io.BytesIO`, as below |

Libraries that ask for one of the missing methods raise `AttributeError`. Read or write the whole file at once for them:

```python
# archive.py
import io
import zipfile

buffer = io.BytesIO()
with zipfile.ZipFile(buffer, "w") as archive:
    archive.writestr("name.txt", "content")
with open("shared/data.zip", "wb") as f:
    f.write(buffer.getvalue())

with open("shared/data.zip", "rb") as f:
    archive = zipfile.ZipFile(io.BytesIO(f.read()))
print(archive.read("name.txt"))
```

A consumer that does this waits for the whole file, so it does not stream.

## pathlib, glob and shutil

| Function | Works? |
|---|---|
| `Path.open`, `read_text`, `write_text`, `read_bytes`, `exists`, `stat`, `iterdir`, `glob`, `mkdir`, `rename`, `unlink` | Yes |
| `Path.write_bytes` | No, `TypeError`: use `open(path, "wb").write(data)` |
| `Path.resolve` | Not from Python 3.13 on, `TypeError`: use `os.path.realpath(path)` or `Path.absolute()` |
| `glob.glob` | Yes |
| `shutil.copy`, `copyfile` | Yes, also into and out of the CAPIO directory |
| `shutil.copy2`, `move`, `copytree` | `fs` only: in memory they fail when they set the times of the file |
| `shutil.rmtree` | Yes, but from Python 3.12 on, only if `shutil` was imported before the context |

To move a file into or out of the CAPIO directory with the files in memory:

```python
# move.py
import shutil

with open("shared/report.txt", "w") as f:
    f.write("report\n")

shutil.move("shared/report.txt", "report.txt", copy_function=shutil.copyfile)
```

## Other modules

| Module | Works? |
|---|---|
| `json`, `csv`, `pickle`, `gzip`, `logging`, `filecmp` | Yes |
| `zipfile`, `tarfile`, `io.TextIOWrapper`, `hashlib.file_digest` | No: go through `io.BytesIO`, or read the file first |
| `tempfile.TemporaryDirectory`, `mkstemp` | Yes |
| `tempfile.NamedTemporaryFile(dir=...)` in the CAPIO directory | No. Elsewhere, yes |
| `sqlite3` | Not through CAPIO: it opens the file in C |
| `import` of a module that is in the CAPIO directory | `fs` only |
| `subprocess.run(["ls"])` | `TypeError`: give the full path of the program, `shutil.which("ls")`, or `shell=True` |

The program that `subprocess` starts [is not under PyCAPIO](processes.md#other-programs). In memory, do not give it a
CAPIO file as `stdin` or `stdout`: its data is lost. Use `capture_output=True`, and write the file yourself.

## NumPy, pandas and others

| Function | `memory` | `fs` |
|---|---|---|
| `numpy.save`, `load` of `.npy`, `savez` | Yes | Yes |
| `numpy.load` of `.npz` | Through `io.BytesIO` | Through `io.BytesIO` |
| `numpy.savetxt`, `loadtxt` | Give an open file, not a path | Yes |
| `ndarray.tofile`, `numpy.fromfile` | No: `fromfile` returns an **empty array** | Yes |
| `numpy.memmap` | No | Yes |
| `pandas`: CSV, JSON, pickle | Yes | Yes |
| `pandas`: Parquet | Through bytes, as below | On disk, without waiting |
| `h5py` | No: the file goes to the real directory | On disk, without waiting |

"On disk, without waiting" means that the library works, but that CAPIO does not see it: a consumer does not wait for
the data. Run it when the producer has ended.

```python
# arrays.py
import io
import numpy as np
import pandas as pd

with open("shared/values.txt", "w") as f:
    np.savetxt(f, [1.0, 2.0])
with open("shared/values.txt") as f:
    print(np.loadtxt(f))

with open("shared/values.bin", "wb") as f:
    f.write(np.arange(3.0).tobytes())
with open("shared/values.bin", "rb") as f:
    print(np.frombuffer(f.read()))

with open("shared/table.parquet", "wb") as f:
    f.write(pd.DataFrame({"x": [1, 2]}).to_parquet())
with open("shared/table.parquet", "rb") as f:
    print(pd.read_parquet(io.BytesIO(f.read())).shape)
```

Import these libraries before the context, as is usual: some of them do not load inside it.

For a step that does most of its I/O in compiled code, use
[CAPIO with `LD_PRELOAD`](../../capio/user/running.md) in place of PyCAPIO. It works below Python, on the system calls.
Do not use both in one process.
