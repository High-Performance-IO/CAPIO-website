# Tests of CALF {#calf_testing}

The C++ tests use GoogleTest. Python binding tests use pytest. Both run on Linux
and macOS, except the Linux-only raw syscall suites.

```bash
cmake -S . -B build -DCALF_TESTS=ON
cmake --build build --parallel
ctest --test-dir build --output-on-failure
```

Run only the Python binding test target with:

```bash
cmake --build build --target calf_python_tests
```
