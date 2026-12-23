# The server {#pycapio_server}

[TOC]

All the steps of a workflow talk to a CAPIO server, one on each node. It is installed with PyCAPIO, as `capio_server`.

## Who starts it

When a process connects to CAPIO and there is no server for its workflow on this machine, PyCAPIO starts one. The last
PyCAPIO process that uses it stops it when it ends. This suits a single process, or steps that run together.

For a workflow of several steps, start it yourself:

- the server stops as soon as **no step is running**. With the files in memory, a step that starts later finds a new,
  empty server, and waits forever for a file that is gone;
- a program that uses CAPIO without PyCAPIO, with `LD_PRELOAD`, is not counted: the server may stop while it works;
- a batch system may end the server together with the step that started it;
- two steps that start at the same moment may both try to start a server;
- you choose its [options](#options), and its output does not mix with that of a step.

```bash
export CAPIO_WORKFLOW_NAME=pycapio_guide_server
capio_server -o capiocl.config_path=workflow.yaml > server.log 2>&1 &
SERVER=$!
until [ -s /dev/shm/${CAPIO_WORKFLOW_NAME}_request_buffer ]; do sleep 0.1; done

# ... the steps of the workflow ...

kill $SERVER
wait $SERVER
```

Do not skip the `until` line: a step that starts before the server is ready may not see it, and start a second one.
[A first workflow](first_workflow.md#the-same-in-one-python-program) does the same from Python.

The server and the steps find each other by the name of the workflow. Two workflows on one machine need two names.

## Keep a server that PyCAPIO started

`CapioContext(teardown_server=False)` leaves the server running at the end of the process, with its files. You then
have to stop it: its process number is in the line `Started CAPIO server with PID: N`. The server also keeps the
standard output of the process open, so a command such as `python3 step.py | tee log` does not end before the server
does.

The server also keeps running if the process that started it, or the last one that uses it, is killed, by `kill` or by a time limit, because Python does not
run its exit functions then. Stop it with `kill N`.

## Options

A server that PyCAPIO starts is for one node, and has only the CAPIO-CL file as an option. For anything else, start
it by hand, with `-o KEY=VALUE` or a YAML file:

```bash
capio_server --genconf > capio.yaml   # a template with all the settings
capio_server --print-config           # the settings in use
capio_server capio.yaml -o capiocl.config_path=workflow.yaml
```

They are described in [Server options](../../capio/user/options.md). For several nodes, see
[Multiple nodes](../../capio/user/backends.md): start a server on each node before the steps.

The steps have few settings of their own, given as
[environment variables](../../capio/user/environment.md). If you change `CAPIO_CACHE_LINES` or
`CAPIO_CACHE_LINE_SIZE`, set the same value for the server and all the steps.

## Its output

The server writes what it does on the standard output and error: the CAPIO-CL file that it reads, the start, and the
shutdown. If a step waits longer than you expect, stop the server and look at the end of its output: it names what it
was still waiting for.

```text
Waiter still running, for 12s: getdents of /parts by 743215: its entries
```

The paths begin with `/`, which is the CAPIO directory. `silent=False` in `CapioContext` prints the settings of the
step, not more output of the server.

## After a crash

A server that ends normally removes its shared memory. After `kill -9`, or a crash, `/dev/shm` still has it, and the next
steps with that name wait for a server that is not there. If no server of the workflow is running, remove it:

```bash
pgrep -af capio_server          # none of this workflow
ls /dev/shm | grep my_workflow
rm /dev/shm/my_workflow* /dev/shm/sem.my_workflow*
```

Check the list before you remove it: the names of other workflows may begin in the same way.
