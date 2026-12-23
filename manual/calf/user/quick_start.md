# Quick start {#calf_quick_start}

## Requirements

- C++17 or later
- CMake 3.16 or later
- Linux when using `SyscallLogger`
- Python 3.10 or later when using the Python bindings

## First log

Add CALF with `FetchContent`:

```cmake
include(FetchContent)

FetchContent_Declare(
  calf
  GIT_REPOSITORY https://github.com/High-Performance-IO/calf.git
  GIT_TAG <commit-sha> # Pin a commit for reproducible builds.
  GIT_SHALLOW TRUE
)

set(CALF_TESTS OFF CACHE BOOL "" FORCE)
set(CALF_BUILD_PYTHON_BINDINGS OFF CACHE BOOL "" FORCE)
FetchContent_MakeAvailable(calf)

# Enables logging and selects Perfetto when CALF_PROTOBUF=ON.
calf_enable_log(my_server ON)
```

Use the logging macros in C++:

```cpp
#include <calf/StlLogger.h>

void handle_request(int tid, const char *path) {
    START_LOG(tid, "path=%s", path);
    LOG("processing");
} // The scope closes and its end timestamp is recorded here.
```

By default, this writes a Perfetto trace to:

```text
./calf_logs/<hostname>/calf_<pid>.perfetto-trace
```

Open the file in <https://ui.perfetto.dev/>.
