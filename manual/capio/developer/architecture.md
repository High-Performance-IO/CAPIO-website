# Architecture {#capio_architecture}

[TOC]

## Source tree

| Directory | Contents |
|---|---|
| `capio/common` | Code shared by the client and the server: requests, constants, shared memory queues |
| `capio/posix` | Interception library, preloaded in the applications |
| `capio/server` | `capio_server` |
| `capio/tests` | Unit, file system streaming, integration and benchmark tests |

## Interception library

`capio/posix` is built twice from the same sources. `libcapio_posix.so` is the memory variant, which streams the data
through the server. `libcapio_posix_fs.so` is the file system variant, which works on the real files. The code that
differs is in `MEMORY_MODE({ ... })` and `FS_MODE({ ... })`.

A system call goes through these levels:

1. `libsyscall_intercept` catches the call and passes it to `Interceptor`.
2. `CapioSyscallAdapter` casts the arguments and calls the class of the handler.
3. The class of the handler, such as `CapioOpen` or `CapioClose`, does the work. It returns the result, a negated `errno`,
   or `CAPIO_TO_KERNEL` when the kernel runs the call.
4. `ClientRequests` sends the requests that the handler needs to the server.

See [Adding a system call](system_calls.md).

## Server

- `ClientRequestManager` receives the requests of the applications and dispatches them to the handlers in
  `capio/server/src/handlers`, one at a time.
- `RemoteListener` receives the requests of the other servers through the selected `Backend`. See
  [Adding a backend](new_backend.md).
- `HomeNodeService` finds the server that holds a file. See [File locations](file_locations.md).
- `StorageManager` holds the files of the node.
- `RuntimeConfiguration` holds the options, their defaults and their validation.

The paths in the requests are virtual: `/` is the `CAPIO_DIR` of the applications.
