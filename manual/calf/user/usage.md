# C++ usage {#calf_usage}

[TOC]

## Regular processes

Use `StlLogger` in code where the C++ standard library is safe. Logging starts
enabled on every thread:

```cpp
#include <calf/StlLogger.h>

void handle_request(int tid, const char *path) {
    START_LOG(tid, "call(path=%s)", path);
    LOG("processing path=%s", path);
    LOG("done");
}
```

## Syscall interceptors

Use `SyscallLogger` where logging must avoid intercepted STL I/O. This backend
is Linux-only and starts disabled to prevent re-entrancy during setup. Enable it
after initialization:

```cpp
#include <calf/SyscallLogger.h>
#include <libsyscall_intercept_hook_point.h>

void setup() {
    SET_CALF_SYSCALL_HANDLER(syscall_no_intercept);
    ENABLE_LOGGER();
}

long hook(long syscall_number, ...) {
    START_LOG(capio_syscall(SYS_gettid), "call()");
    // Handle the syscall.
}
```

`SET_CALF_SYSCALL_HANDLER` redirects CALF's internal syscalls through
`syscall_no_intercept`. Temporarily suspend logging around operations that must
not be captured:

```cpp
void internal_operation() {
    DISABLE_LOGGER(); // Logging is restored when this scope exits.
    // Perform internal syscalls.
}
```

## Macros

| Macro | Description |
|---|---|
| `START_LOG(tid, fmt, ...)` | Creates a scoped `Logger log` RAII object. |
| `LOG(fmt, ...)` | Adds an event to the current scope. |
| `ERR_EXIT(fmt, ...)` | Logs and terminates, or throws when configured to continue on error. |
| `ENABLE_LOGGER()` | Enables logging on the calling thread. |
| `DISABLE_LOGGER()` | Suspends logging until the current C++ scope exits. |
| `DBG(tid, lambda)` | Wraps a lambda in a debug-only scope; compiled out in release builds. |
| `SET_CALF_SYSCALL_HANDLER(handler)` | Sets the non-intercepted syscall handler for `SyscallLogger`. |
