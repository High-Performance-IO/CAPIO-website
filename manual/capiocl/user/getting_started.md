# Getting started {#capiocl_getting_started}

[TOC]

## Requirements

- A C++17 compiler
- CMake 3.15 or newer
- `bash`, used while configuring to embed the JSON schemas into the library
- libcurl, only to build the tests

The other dependencies (jsoncons, yaml-cpp, toml++ and CALF, plus GoogleTest and pybind11 when
needed) are used from the system if installed, and downloaded by CMake otherwise.

## Build and install

```bash
git clone https://github.com/High-Performance-IO/CAPIO-CL.git
cmake -S CAPIO-CL -B CAPIO-CL/build -DCMAKE_BUILD_TYPE=Release
cmake --build CAPIO-CL/build -j
cmake --install CAPIO-CL/build --prefix /usr/local
```

The CMake options, and the use of the library in another project, are in the
[developer guide](../developer/building.md).

## Python

```bash
pip install py_capio_cl     # released versions, from PyPI
pip install .               # from the root of a source checkout
```

## A first document

A sequencer writes a file that an aligner reads while it is still being written:

```yaml
version: "2.0"
name: genomics_pipeline

graph:
  - data/raw/reads.fastq:
      type: file
      producers: [sequencer]
      consumers: [aligner]
      streaming:
        commit: on_close      # complete at the first close()
        mode: no_update       # readable while being written
      storage:
        media: memory
```

```json
{
  "version": "2.0",
  "name": "genomics_pipeline",
  "graph": [
    {
      "data/raw/reads.fastq": {
        "type": "file",
        "producers": ["sequencer"],
        "consumers": ["aligner"],
        "streaming": { "commit": "on_close", "mode": "no_update" },
        "storage": { "media": "memory" }
      }
    }
  ]
}
```

## Load it

Save the YAML form as `workflow.yaml`. In C++:

```cpp
#include <iostream>
#include <memory>

#include "capiocl.hpp"
#include "capiocl/engine.h"
#include "capiocl/parser.h"

int main() {
    capiocl::configuration::CapioClConfiguration config(
        {{"capiocl.config_path", "workflow.yaml"}});
    std::unique_ptr<capiocl::engine::Engine> engine(capiocl::parser::Parser::parse(config));

    std::cout << engine->getCommitRule("data/raw/reads.fastq") << std::endl; // on_close
    engine->print();
}
```

In Python:

```python
import py_capio_cl

config = py_capio_cl.CapioClConfiguration({"capiocl.config_path": "workflow.yaml"})
engine = py_capio_cl.Parser.parse(config)

print(engine.getCommitRule("data/raw/reads.fastq"))  # on_close
```

Continue with the [semantics](semantics.md) of the rules, or the
[programming guide](../developer/programming.md).
