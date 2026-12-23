# A first workflow {#pycapio_first_workflow}

[TOC]

A producer writes a file for five seconds, and a consumer reads it. They run one after the other first, and then at the
same time, with the same code.

## The two steps

In an empty directory, write `producer.py`:

```python
# producer.py
import time

with open("shared/numbers.txt", "w") as f:
    for block in range(5):
        f.write(f"{block}\n" * 200_000)
        print(f"wrote block {block}", flush=True)
        time.sleep(1)
```

and `consumer.py`:

```python
# consumer.py
import time

start = time.time()
last = None
with open("shared/numbers.txt") as f:
    for line in f:
        if line != last:
            last = line
            print(f"block {line.strip()} after {time.time() - start:.0f} s", flush=True)
```

Without PyCAPIO, the consumer has to wait for the end of the producer:

```bash
mkdir shared
python3 producer.py
python3 consumer.py
```

If you start it earlier, it fails because the file is not there, or it reads a part of the file and takes it for the
whole. Remove the directory before you go on, to see that the next run does not use it:

```bash
rm shared/numbers.txt
rmdir shared
```

## Describe the workflow

`workflow.yaml` tells CAPIO who writes the file, who reads it, and when it can be read:

```yaml
# workflow.yaml
version: "2.0"
name: pycapio_guide_first
graph:
  - numbers.txt:
      type: file
      producers: [producer]
      consumers: [consumer]
      streaming:
        commit: on_close
        mode: no_update
```

- `numbers.txt` is a name inside the CAPIO directory, not a path from where you run the steps.
- `commit: on_close`: the file is complete when the producer closes it.
- `mode: no_update`: what is written does not change afterwards, so it can be read before the file is complete.

[Describing the workflow](configuration.md) explains the other rules.

## Start the server

The files go through a CAPIO server. Start it, and wait until it is ready:

```bash
export CAPIO_WORKFLOW_NAME=pycapio_guide_first
capio_server -o capiocl.config_path=workflow.yaml > server.log 2>&1 &
until [ -s /dev/shm/${CAPIO_WORKFLOW_NAME}_request_buffer ]; do sleep 0.1; done
```

## Run the steps together

```bash
pycapio --capio-dir shared --app-name consumer consumer.py > consumer.log &
pycapio --capio-dir shared --app-name producer producer.py
wait %2
cat consumer.log
```

The consumer starts first, waits for the file, and then gets each block when it is written, not after five seconds:

```text
block 0 after 0 s
block 1 after 1 s
block 2 after 2 s
block 3 after 3 s
block 4 after 4 s
```

The first number can be 1 on a slow start. The lines that begin with `[[PyCAPIO]]` come from the launcher.

The directory `shared` still does not exist: by default the files are in the memory of the server. See
[The two variants](variants.md) to have them on disk.

## Stop the server

```bash
kill %1
unset CAPIO_WORKFLOW_NAME
```

The files of the workflow end with it.

> [!WARNING]
> If no server is running, the first step starts one, and stops it when it ends. That is enough for one process, but
> with two steps the other one may lose the server while it still needs it, and then waits forever. Start the server
> yourself for a workflow of several steps: see [The server](server.md).

## The same in one Python program

`CapioContext` does the work of the launcher for one function. This program starts the server and the two steps:

```python
# pipeline.py
import multiprocessing
import os
import subprocess
import time

from pycapio import CapioContext

WORKFLOW = "pycapio_guide_first"

@CapioContext(capio_dir="shared", app_name="producer", workflow_name=WORKFLOW)
def produce():
    with open("shared/numbers.txt", "w") as f:
        for block in range(3):
            f.write(f"{block}\n" * 200_000)
            time.sleep(1)

@CapioContext(capio_dir="shared", app_name="consumer", workflow_name=WORKFLOW)
def consume():
    start = time.time()
    last = None
    with open("shared/numbers.txt") as f:
        for line in f:
            if line != last:
                last = line
                print(f"block {line.strip()} after {time.time() - start:.0f} s", flush=True)

def start_server(configuration):
    with open("server.log", "w") as log:
        server = subprocess.Popen(["capio_server", "-o", f"capiocl.config_path={configuration}"],
                                  env={**os.environ, "CAPIO_WORKFLOW_NAME": WORKFLOW}, stdout=log, stderr=log)
    ready = f"/dev/shm/{WORKFLOW}_request_buffer"
    while not (os.path.exists(ready) and os.path.getsize(ready)):
        if server.poll() is not None:
            raise RuntimeError("the CAPIO server ended, see server.log")
        time.sleep(0.1)
    return server

if __name__ == "__main__":
    server = start_server("workflow.yaml")
    steps = [multiprocessing.Process(target=step) for step in (consume, produce)]
    for step in steps:
        step.start()
    for step in steps:
        step.join()
    server.terminate()
    server.wait()
```

```bash
python3 pipeline.py
```

The two steps must be two processes: [Processes, threads and MPI](processes.md) tells why.
