# Streaming through the file system {#capio_fs_streaming}

`libcapio_posix.so` keeps the files of `CAPIO_DIR` in memory, while `libcapio_posix_fs.so` leaves them on the file
system and only coordinates who waits for what. Preload one or the other for the whole workflow, as they cannot be
mixed (the server refuses a process that uses the other one), and keep the inputs of the workflow outside
`CAPIO_DIR`, which is a working directory.

File system streaming needs `CAPIO_DIR` to exist, on a file system that the nodes share. Each server streams through
one directory: its `capio.root` if given, else the `CAPIO_DIR` of its first `libcapio_posix_fs.so` process (the server
prints a warning). It refuses a `libcapio_posix_fs.so` process whose `CAPIO_DIR` is another directory. The commit tokens
and, by default, the `on_close:N` counters are kept in that directory.
