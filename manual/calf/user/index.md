# CALF user guide {#calf_user}

CALF is a structured, header-only C++17 logging library for the
[CAPIO](https://github.com/High-Performance-IO/capio) ecosystem. It records
RAII scopes and events in one of two file formats:

- **Perfetto** is the preferred format. It produces compact, streaming
  `.perfetto-trace` files that open directly in the
  [Perfetto UI](https://ui.perfetto.dev/).
- **JSON** is the dependency-free fallback. It produces readable `.log` files
  containing valid, indented JSON.

CALF provides three logging backends:

- `StlLogger` uses `std::fstream` and is intended for regular C++ processes.
- `SyscallLogger` uses raw Linux syscalls and is intended for syscall
  interceptors or other environments where the STL is unsafe.
- `StdOutLogger` writes human-readable messages to standard output.

`StlLogger` and `SyscallLogger` support both Perfetto and JSON with the same
logging macros. The selected file format is fixed when a target is built.

1. @subpage calf_quick_start "Quick start".
2. @subpage calf_formats "Log formats": Perfetto and JSON.
3. @subpage calf_usage "C++ usage": backends and macros.
4. @subpage calf_python "Python bindings".
5. @subpage calf_configuration "Configuration": CMake options and environment variables.
