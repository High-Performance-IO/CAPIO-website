#include "start_go.hpp"

#include <cstddef>
#include <fstream>
#include <iterator>
#include <mutex>
#include <vector>

#include <unistd.h>

namespace {
/// What starts a Go library: it reads the arguments, the environment and the auxiliary vector of the
/// process, which the system leaves in memory one after the other.
using Start = void (*)(int argc, char **argv);
} // namespace

#if defined(__APPLE__)
// Go starts with the program there, as the system starts it
void start_go() {}
#else
// CMakeLists.txt moves the pointers of libtailscale from .init_array to this section, and the linker
// tells where it is
extern "C" const Start __start_capio_go_start[];
extern "C" const Start __stop_capio_go_start[];

void start_go() {
    static std::once_flag once;
    std::call_once(once, [] {
        static char name[] = "capio-tools";
        // Go keeps it as long as the process lives
        static auto *block = new std::vector<char *>{name, nullptr};
        for (char **variable = environ; variable != nullptr && *variable != nullptr; ++variable) {
            block->push_back(*variable);
        }
        block->push_back(nullptr);

        std::ifstream file("/proc/self/auxv", std::ios::binary);
        const std::vector<char> auxiliary{std::istreambuf_iterator<char>(file), {}};
        const size_t at = block->size();
        // at least one pair of zeros, which ends it, if the file cannot be read
        block->resize(at + auxiliary.size() / sizeof(char *) + 2, nullptr);
        for (size_t i = 0; i + sizeof(char *) <= auxiliary.size(); i += sizeof(char *)) {
            (*block)[at + i / sizeof(char *)] =
                *reinterpret_cast<char *const *>(auxiliary.data() + i);
        }

        for (const Start *start = __start_capio_go_start; start != __stop_capio_go_start; ++start) {
            (*start)(1, block->data());
        }
    });
}
#endif
