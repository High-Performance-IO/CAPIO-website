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

Finally, to be able to use the newly created backend, add a static `make` member to the backend class. It owns the
constructor arguments and reads the backend-specific settings from `RuntimeConfiguration`. Then modify the function
`select_backend()`, defined inside `capio/server/include/remote/listener.hpp`, by adding a conditional branch before the
final return statement. The branch compares the backend name with the one chosen by the user and calls the new backend's
`make` member. Keep the constructor available for unit tests that inject test doubles or need explicit settings.

The last thing to do, is to let the user know that your backend actually exists. To do this, change the help of the
option `capio.backend.selected` (`CAPIO_SERVER_CONFIG_BACKEND_TYPE_HELP` in `capio/common/constants.hpp`) to include the
name of your backend. Backend-specific settings go in the option table of `capio/server/src/runtime_configuration.cpp`, under `capio.backend.<name>.*`, so that they are validated and
documented by `capio_server --genconf`.
