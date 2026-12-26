# Concepts {#capio_concepts}

[TOC]

## Components of a deployment

A CAPIO deployment has three parts:

- **`capio_server`**, one per node. It tracks the files of the workflow, and talks to the servers of the other nodes.
- **An interception library**, preloaded into each application with `LD_PRELOAD`. It catches the system calls on the
  files below the directory named by `CAPIO_DIR`, and leaves every other call to the kernel.
- **A [CAPIO-CL](https://github.com/High-Performance-IO/CAPIO-CL) configuration file**, which says which step produces
  and consumes each file, and when the data of a file can be consumed.

There are two interception libraries, for two ways of streaming:

- `libcapio_posix.so` keeps the files of `CAPIO_DIR` in the memory of the servers: `CAPIO_DIR` does not even have to
  exist. CAPIO moves the data.
- `libcapio_posix_fs.so` leaves them on the file system: `CAPIO_DIR` exists, on a file system that the nodes share.
  CAPIO only coordinates who waits for what.

A workflow uses one of the two, see [Streaming through the file system](fs_streaming.md).

## Commit of a file

The data of a file is available to its consumers according to two rules of the CAPIO-CL file. The *commit rule* states
when the file is complete, and the *mode* states whether it can be read before that. See the
[CAPIO-CL documentation](../../capiocl/user/semantics.md) for the full semantics.

> [!NOTE]
> Opening a file that does not exist yet without `O_CREAT` blocks until another step creates it. If the opening step is
> the file's producer (the file is in its `output_stream`), the open fails with `ENOENT` instead, since no other step
> would create the file.

## Reading and writing a file

With `libcapio_posix.so`, read and write calls check the descriptor's access mode. A read on a descriptor opened only for writing, or a write on one opened only for reading, fails with `EBADF`, including a zero-length call. The vectored forms `readv` and `writev` behave the same way. Descriptors opened with `O_PATH` are neither readable nor writable.

## Sparse files

With `libcapio_posix.so`, a read that crosses a hole in a sparse file returns zero bytes for the hole and then the data stored after it. The read ends at the logical end of the file, not at the first hole. This also applies when the read was waiting for data before the producer wrote the later sector.

## Truncating a file

With `libcapio_posix.so`, opening an existing file with `O_TRUNC` or `creat` empties it. A subsequent read or `fstat` reports size zero and end-of-file until new data is written.

## Commit of a directory

A directory (`dirname`) with the rule `on_n_files` is complete when it has `n_files` entries, whatever the rule of its
files. With `libcapio_posix.so`, one with `on_close` or `on_termination` is complete when its producer terminates, and
has `n_files` entries if that is given. Until then, a client that lists a `no_update` directory gets the entries as
they appear, and waits for the next one.

## Virtual file system

The server does not use `CAPIO_DIR`. It sees a virtual file system whose `/` is the `CAPIO_DIR` of the applications:
the file `CAPIO_DIR/d/f` is `/d/f` to the server, whatever directory `CAPIO_DIR` is on each node. The names in the
configuration file are paths of that virtual file system too: `d/f` and `/d/f` both mean `CAPIO_DIR/d/f`.

`CAPIO_DIR` is an empty mount point: files already in that directory are ignored, and with `libcapio_posix.so` the
directory does not even have to exist. A server keeps files on disk (those the configuration does not keep in memory,
and every file of file system streaming) only once it knows the real directory behind `/`: the one given with
`capio.root`, or else the `CAPIO_DIR` of its first `libcapio_posix_fs.so` application. Without it, every file stays in
memory.

## Home node of a file

With several nodes, every file is held by one server, its home. By default (`create`) it is the server of the first
producer. A CAPIO-CL 2.0 file can name the node instead:

```yaml
version: "2.0"
name: my_workflow
graph:
  - result.dat:
      type: file
      producers: [writer]
      storage:
        home_node: node01   # the host name of a node running a CAPIO server
```

Producers on other nodes send the home what they write. If the named node is not connected after
`capio.location.query_timeout_ms`, the file stays on the node that produces it, and the server prints a warning.
