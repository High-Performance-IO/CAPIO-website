# Continuous integration and releases {#capio_releases}

The [CI pipeline](https://github.com/High-Performance-IO/capio/actions/workflows/ci-tests.yaml) runs in stages, and a
failure stops the stages that follow:

1. Unit tests on every supported compiler, tests in the Docker image, and multinode tests
2. Upload of the coverage reports to Codecov
3. `clang-format` and `codespell` checks
4. Check of the Doxygen comments, tests with sanitizers, and the memory allocator benchmark
5. Release, on pushes to `master` only

The code is built and tested only when a pull request or a push changes C or C++ code (not just its comments), CMake
files, the `Dockerfile` or other files under `capio/`. Otherwise, for example for documentation or workflow changes,
only the format, spelling and Doxygen checks run. `scripts/code_changed.sh <base> <head>` tells which case applies.

A release is made from the version in `CMakeLists.txt`, if there is no tag for it yet. A version with a suffix
(`CAPIO_VERSION_SUFFIX`, such as `-alpha.1`) becomes a GitHub pre-release; a version without it becomes a release, and
its Docker image is pushed. After a release, the manual is told of the new version: see
[Manual](https://github.com/High-Performance-IO/capio-tools/blob/master/docs/manual.md#release-of-a-component).
