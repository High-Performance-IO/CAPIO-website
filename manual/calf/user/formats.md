# Log formats {#calf_formats}

[TOC]

## Perfetto format

Perfetto is selected when a target links to `calf::protobuf`. The
`calf_enable_log` helper does this automatically when `CALF_PROTOBUF=ON`:

```cmake
# Automatic: Perfetto if available, otherwise JSON.
calf_enable_log(my_server ON)

# Explicit: require Perfetto. Configuration fails if CALF_PROTOBUF=OFF.
calf_enable_log(my_server ON PROTOBUF)
```

You can also select it by linking the target directly:

```cmake
target_link_libraries(my_server PRIVATE calf::protobuf)
```

CALF writes a standard Perfetto TrackEvent protobuf stream. Its logging model
maps to Perfetto as follows:

| CALF operation | Perfetto representation |
|---|---|
| `START_LOG(...)` | Slice begin on the calling thread's track |
| Scope destruction | Slice end on the same track |
| `LOG(...)` | Instant event on the same track |
| C++ function name | Event name |
| Formatted message | `args` debug annotation |
| Source file and line | Perfetto source location |
| Nested CALF scopes | Nested Perfetto slices |

All threads in a process write to one trace:

```text
$CALF_LOG_DIR/<hostname>/<component>_<pid>.perfetto-trace
```

Each thread has its own Perfetto track. Timestamps use the monotonic clock in
nanoseconds. Writes are synchronized so packets from different threads cannot
interleave. Separate processes always use separate files.

The trace is streamed as logging occurs; CALF does not build the complete trace
in memory. `StlLogger` uses generated protobuf support for the schema, while
`SyscallLogger` writes compatible protobuf bytes through raw syscalls.

CMake uses any installed Google Protobuf package that provides `protoc` and
generates the schema with it. Otherwise, it downloads Protobuf through
`FetchContent`.

## JSON fallback

JSON is selected automatically by `calf_enable_log(target ON)` when
`CALF_PROTOBUF=OFF`. It can also be requested explicitly:

```cmake
# Disable protobuf support for the whole CALF build.
set(CALF_PROTOBUF OFF CACHE BOOL "" FORCE)
FetchContent_MakeAvailable(calf)
calf_enable_log(my_server ON)

# Or keep protobuf available but use JSON for this target.
calf_enable_log(my_tool ON JSON)
```

Directly linking `calf::stl` or `calf::syscall` also uses JSON unless the target
additionally receives the Perfetto configuration through `calf::protobuf`:

```cmake
target_link_libraries(my_server PRIVATE calf::stl)
target_link_libraries(my_interceptor PRIVATE calf::syscall)
```

This is a build-time fallback. CALF does not switch formats at runtime or
convert an existing Perfetto trace to JSON.

JSON output uses one file per thread:

```text
$CALF_LOG_DIR/<component>/<hostname>/<prefix><tid>.log
```

The default prefix is `stl_` for `StlLogger` and `syscall_` for
`SyscallLogger`. `CALF_LOG_PREFIX` overrides it.

Each file contains one root array. Every `START_LOG` scope is an object, and
each `LOG` call is an event in that scope's `events` array:

```json
[
  {
    "invoker": "capio_openat",
    "file": "posix/open.cpp",
    "line": 77,
    "ts_enter": 42,
    "args": "dirfd=4, pathname=/tmp/foo, flags=0",
    "events": [
      { "ts": 43, "invoker": "get_file_location", "file": "location.hpp", "line": 96, "args": "path=/tmp/foo" },
      { "ts": 44, "invoker": "get_file_location", "file": "location.hpp", "line": 96, "args": "file found on node host0" }
    ],
    "ts_exit": 45
  }
]
```

Scope fields:

| Field | Meaning |
|---|---|
| `invoker` | Function that opened the scope |
| `file`, `line` | Source location of `START_LOG` |
| `ts_enter` | Scope start time in elapsed milliseconds |
| `args` | Expanded `START_LOG` format string |
| `events` | Ordered `LOG` events and any nested scopes |
| `ts_exit` | Scope end time in elapsed milliseconds |

Event fields:

| Field | Meaning |
|---|---|
| `ts` | Event time in elapsed milliseconds |
| `invoker` | Function associated with the enclosing logger |
| `file`, `line` | Source location associated with the logger |
| `args` | Expanded `LOG` format string |

Strings are JSON-escaped, and the file remains valid JSON after each completed
outer scope. Multiple outer scopes are appended to the same root array.
