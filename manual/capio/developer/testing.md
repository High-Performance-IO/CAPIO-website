# Build and tests {#capio_testing}

## Run the tests

Build with the tests, and install them next to CAPIO:

```bash
cmake -B build -DCMAKE_BUILD_TYPE=Debug -DCAPIO_BUILD_TESTS=ON -DCAPIO_LOG=ON
cmake --build build -j$(nproc)
sudo cmake --install build
sudo ldconfig
```

The unit tests of the client and of the server, and the file system streaming tests, run on their own:

```bash
CAPIO_DIR=/tmp capio_posix_unit_tests
CAPIO_DIR=/tmp capio_server_unit_tests
capio_fs_streaming_tests
```

The system call tests run preloaded, with a server:

```bash
mkdir -p /tmp/capio && cd /tmp/capio
echo '{"name": "CAPIO", "IO_Graph": [], "exclude": ["/aNonExistingFile", "/"]}' > test_config.json
capio_server -o capiocl.config_path=test_config.json &
sleep 5
CAPIO_DIR=/tmp/capio LD_PRELOAD=libcapio_posix.so capio_syscall_unit_tests
kill %1
```

The multinode tests run in containers, see [`capio/tests/integration`](https://github.com/High-Performance-IO/capio/tree/master/capio/tests/integration):

```bash
docker build --build-arg CAPIO_BUILD_TESTS=ON --build-arg CMAKE_BUILD_TYPE=Debug \
  --build-arg ENABLE_COVERAGE=ON --target coverage --tag alphaunito/capio:multinode .
cd capio/tests/integration
docker compose up --abort-on-container-failure
docker compose down -v
```

## Code style

C++ sources are formatted with `clang-format` 23.1.5 and the `.clang-format` file of the repository, and spelling is
checked with [codespell](https://github.com/codespell-project/codespell).

## Documentation

A change of behaviour, of an option or of the configuration is documented in this manual, by a pull request to capio-tools
that the pull request of CAPIO links. See [Manual](https://github.com/High-Performance-IO/capio-tools/blob/master/docs/manual.md#changing-the-documentation).
