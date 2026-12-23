# Build and integration {#capiocl_building}

[TOC]

## CMake options

| CMake option            | Default                          | Effect                                |
|-------------------------|----------------------------------|---------------------------------------|
| `CAPIO_CL_BUILD_TESTS`  | `OFF`                            | Build the `CAPIO_CL_tests` executable |
| `BUILD_PYTHON_BINDINGS` | `OFF`                            | Build the Python module               |
| `CAPIO_CL_INSTALL`      | `ON` for a standalone build      | Add the install rules                 |
| `CALF_PROTOBUF`         | `OFF` in Release, `ON` otherwise | Protobuf logging backend              |

## Use the library in a CMake project

With an installed CAPIO-CL:

```cmake
find_package(CAPIO-CL CONFIG REQUIRED)
target_link_libraries(my_target PRIVATE CAPIO-CL::libcapio_cl)
```

The CMake package is not exported when `CALF_PROTOBUF` is `ON` and CALF is downloaded during the
build: install a Release build, or set `-DCALF_PROTOBUF=OFF`.

Without installing it:

```cmake
include(FetchContent)
FetchContent_Declare(
        capio_cl
        GIT_REPOSITORY https://github.com/High-Performance-IO/CAPIO-CL.git
        GIT_TAG main
)
FetchContent_MakeAvailable(capio_cl)
target_link_libraries(my_target PRIVATE libcapio_cl)
```

## Tests

```bash
cmake -B build -DCAPIO_CL_BUILD_TESTS=ON
cmake --build build -j
```

This builds the `CAPIO_CL_tests` executable. The tests of the Python module are in `tests/python` and run with `pytest`
after `pip install .`.
