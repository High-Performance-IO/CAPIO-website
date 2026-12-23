# Adding a backend {#capio_new_backend}

To implement a new backend for CAPIO, first create a new backend file inside the
directory `capio/server/include/remote/backend/` (and its sources in
`capio/server/src/`). This file must be included inside the
file `capio/server/include/remote/backend/include.hpp`.

## Class requirements

The newly created backend must extend the class `Backend` (defined in `capio/server/include/remote/backend.hpp`)
and implements its methods. More methods can be implemented, but CAPIO will only use the ones that are defined
into the interface.

## Registration

Finally, to be able to use the newly created backend, the function `select_backend()`, defined inside the file
`capio/server/include/remote/listener.hpp`, has to be modified. In particular, a new conditional branch should be added before
the final return statement, comparing the new backend name with the one chosen by the user, returning an instance of the
new backend if the names matches.

The last thing to do, is to let the user know that your backend actually exists. To do this, change the help of the
option `capio.backend.selected` (`CAPIO_SERVER_CONFIG_BACKEND_TYPE_HELP` in `capio/common/constants.hpp`) to include the
name of your backend. Backend-specific settings go in the option table of `capio/server/src/runtime_configuration.cpp`, under `capio.backend.<name>.*`, so that they are validated and
documented by `capio_server --genconf`.
