# Running a workflow {#capio_running}

[TOC]

The code of the applications does not change.

## Write a configuration file

Write a CAPIO-CL configuration file to inject streaming into your workflow. Refer to the
[CAPIO-CL repository](https://github.com/High-Performance-IO/CAPIO-CL) and the
[CAPIO-CL docs](https://capio.hpc4ai.it/capiocl/) for details. A minimal example, `conf.json`:

```json
{
  "name": "my_workflow",
  "IO_Graph": [
    {
      "name": "writer",
      "input_stream": [],
      "output_stream": ["file0.dat", "file1.dat"],
      "streaming": [
        { "name": ["file0.dat"], "committed": "on_close" },
        { "name": ["file1.dat"], "committed": "on_termination" }
      ]
    },
    {
      "name": "reader",
      "input_stream": ["file0.dat", "file1.dat"],
      "output_stream": []
    }
  ]
}
```

Here `reader` can read `file0.dat` as soon as `writer` closes it, and `file1.dat` once `writer` terminates.

The rules are described in [Concepts](concepts.md).

## Launch the CAPIO servers

Start one server per node. Put the settings in a YAML file, for example `capio.yaml`:

```yaml
capiocl:
  config_path: conf.json   # the CAPIO-CL file written above
capio:
  backend:
    selected: mtcl         # only to use several nodes
```

and start the server with it:

```bash
capio_server capio.yaml
```

`capio_server --genconf > capio.yaml` writes a template that documents every setting. A single setting can also be
given on the command line, without a file: `capio_server -o capiocl.config_path=conf.json`.

All the settings are described in [Server options](options.md). To start a server without a CAPIO-CL configuration file,
leave `capiocl.config_path` unset.

## Launch the applications

Set the environment variables and preload the interception library:

```bash
CAPIO_DIR=your_capiodir          \
CAPIO_WORKFLOW_NAME=my_workflow  \
CAPIO_APP_NAME=writer            \
LD_PRELOAD=libcapio_posix.so     \
./your_app <args>
```

> [!WARNING]
> If `CAPIO_DIR` is not set, the application runs without CAPIO intercepting its system calls. If
> `CAPIO_WORKFLOW_NAME` and `CAPIO_APP_NAME` are not set, they default to `CAPIO` and `default_app`, which will not
> match the steps described in your CAPIO-CL configuration file.

## Shut down the servers

To shut down a server, send it `SIGTERM` or `SIGINT` (e.g. `killall capio_server`). The server releases its resources
and exits.

## Examples

[High-Performance-IO/IO-pattern-benchmarks](https://github.com/High-Performance-IO/IO-pattern-benchmarks) contains
producer, consumer and producer-consumer applications that exercise different file access patterns and workflow
topologies, with a CAPIO-CL configuration and a script to run them on CAPIO.
