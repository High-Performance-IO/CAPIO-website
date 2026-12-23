#include <iostream>

#include "utils/runtime_configuration.hpp"

/// Writes what `capio_server --genconf` writes, without a build of the server.
int main() {
    RuntimeConfiguration::writeTemplate(std::cout);
    return 0;
}
