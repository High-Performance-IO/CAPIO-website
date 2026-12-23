# Installation of PyCAPIO {#pycapio_installation}

[TOC]

## Requirements

| Requirement | |
|---|---|
| **System** | Linux |
| **Python** | 3.10 or later |
| **To build from source** | CMake, a C++17 compiler, Git, the headers of Python, and network access |
| **MPI** | Optional |

The package contains the CAPIO server, `capio_server`, and the CAPIO client. There is no need to install
[CAPIO](../../capio/user/installation.md) as well.

## From PyPI

```bash
python3 -m venv venv
source venv/bin/activate
pip install pycapio
```

There are prebuilt wheels for CPython 3.10 to 3.14, on x86_64 and aarch64. Elsewhere, `pip` builds PyCAPIO from source.

> [!IMPORTANT]
> This page belongs to the manual of the development version. The latest release on PyPI, 0.0.2, is older: for example,
> it has no `variant` option. Install from source to follow this guide, or read the manual of the release.

## From source

```bash
git clone https://github.com/High-Performance-IO/PyCAPIO.git
cd PyCAPIO
python3 -m venv venv
source venv/bin/activate
pip install .
```

The build downloads CAPIO and compiles it, which takes some minutes. If CMake finds MPI, the server is built with its MPI
backends.

## Check the installation

```bash
pycapio --help
capio_server --help
python3 -c "import pycapio"
```

`capio_server` is installed next to `pycapio`, in the `bin` directory of the virtual environment. PyCAPIO looks for it in
`PATH`, so activate the environment also in the scripts of a batch system, or give the path of the server with the
`server_exec_path` parameter of [`CapioContext`](usage.md#capiocontext).

Then run [a first workflow](first_workflow.md).
