# The CAPIO middleware

The CAPIO middleware (Cross-Application Programmable I/O), is the reference implementation of the CAPIO-CL language, aimed at injecting streaming capabilities to workflow steps without changing the application codebase. It has been proven to work with C/C++ binaries, Fortran Binaries, JAVA, python and bash. 

## Compile CAPIO

CAPIO only works on LINUX kernel using the GLIBC library. At the moment, only `x86_64` systems are supported (`i386` archs might be supported but it has not been tested, nor it is in the future goals to test it). This limitation is due to the compatibility of the intercepting library that CAPIO uses. We are actively working on porting the intercepting library to both `RISC-V` and `ARM64` architecutres, but there is no eta on that.

### Dependencies

CAPIO depends on the following software that needs to be manually installed:

- `cmake >=3.15`
- `c++17` or newer (the CAPIO middleware uses the C++17 standard)
- `openmpi`
- `pthreads`

The following dependencies are automatically fetched during cmake configuration phase, and compiled when required.

- [syscall_intercept](https://github.com/pmem/syscall_intercept) to intercept syscalls
- [Taywee/args](https://github.com/Taywee/args) to parse server command line inputs
- [simdjson/simdjson](https://github.com/simdjson/simdjson) to parse json configuration files

### Compile

```bash
git clone https://github.com/High-Performance-IO/capio.git capio && cd capio
mkdir build && cd build
cmake -DCMAKE_BUILD_TYPE=Release ..
cmake --build . -j$(nproc)
sudo cmake --install .
```

It is also possible to enable log in CAPIO, by defining `-DCAPIO_LOG=TRUE` (be aware that the logger heavily slows workflow execution time, and will generate huge log files) in the cmake phase, as long as the target is *Debug*. In this case then, the cmake command will be:

`cmake -DCMAKE_BUILD_TYPE=Debug -DCAPIO_LOG=ON ..`

## Docker images

Docker images with CAPIO pre compiled and installed are vailable at [Dockerhub](https://hub.docker.com/r/alphaunito/capio)

## Use CAPIO in your code

Good news! You don't need to modify your code to benefit from the features of CAPIO. You have only to do three steps (
the first is optional).

1) Write a configuration file for injecting streaming capabilities to your workflow (see [CAPIO_CL](../coord-language/index.md) documentation for this step)

2) Launch the CAPIO daemons with MPI passing the (eventual) configuration file as argument on the machines in which you
   want to execute your program (one daemon for each node). If you desire to specify a custom folder
   for capio, set `CAPIO_DIR` as a environment variable.
```bash
[CAPIO_DIR=your_capiodir] [mpiexec -N 1 --hostfile your_hostfile] capio_server -c conf.json 
```

> if `CAPIO_DIR` is not specified when launching capio_server, it will default to the current working directory of
> capio_server.

3) Launch your programs preloading the CAPIO shared library like this:
```bash
CAPIO_DIR=your_capiodir      \
CAPIO_WORKFLOW_NAME=wfname   \ 
CAPIO_APP_NAME=appname       \
LD_PRELOAD=libcapio_posix.so \ 
./your_app <args>
```

> `CAPIO_DIR` must be specified when launching a program with the CAPIO library. if `CAPIO_DIR` is not specified, CAPIO
> will not intercept syscalls.




### Available environment variables

CAPIO can be controlled through the usage of environment variables. The available variables are listed below:

#### Global environment variable

- `CAPIO_DIR` This environment variable tells to both server and application the mount point of capio;
- `CAPIO_LOG_LEVEL` this environment tells both server and application the log level to use. This variable works only
  if `-DCAPIO_LOG=TRUE` was specified during cmake phase;
- `CAPIO_LOG_PREFIX` This environment variable is defined only for capio_posix applications and specifies the prefix of
  the logfile name to which capio will log to. The default value is `posix_thread_`, which means that capio will log by
  default to a set of files called `posix_thread_*.log`. An equivalent behaviour can be set on the capio server using
  the `-l` option;
- `CAPIO_LOG_DIR` This environment variable is defined only for capio_posix applications and specifies the directory
  name to which capio will be created. If this variable is not defined, capio will log by default to `capio_logs`. An
  equivalent behaviour can be set on the capio server using the `-d` option;
- `CAPIO_CACHE_LINES`: This environment variable controls how many lines of cache are presents between posix and server
  applications. defaults to 10 lines;
- `CAPIO_CACHE_LINE_SIZE`: This environment variable controls the size of a single cache line. defaults to 256KB;

#### Server only environment variable

- `CAPIO_FILE_INIT_SIZE`: This environment variable defines the default size of pre allocated memory for a new file
  handled by capio. Defaults to 4MB. Bigger sizes will reduce the overhead of malloc but will fill faster node memory.
  Value has to be expressed in bytes;
- `CAPIO_PREFETCH_DATA_SIZE`: If this variable is set, then data transfers between nodes will be always, at least of the
  given value in bytes;

#### Posix only environment variable

> The following variables are mandatory. If not provided to a posix, application, CAPIO will not be able to correctly
> handle the
> application, according to the specifications given from the json configuration file!

- `CAPIO_WORKFLOW_NAME`: This environment variable is used to define the scope of a workflow for a given step. Needs to
  be the same one as the field `"name"` inside the json configuration file;
- `CAPIO_APP_NAME`: This environment variable defines the app name within a workflow for a given step;
