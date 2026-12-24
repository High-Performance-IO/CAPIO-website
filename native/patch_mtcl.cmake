# Run in the sources of MTCL when they are fetched. The mutex of the pool of TCP requests is a static
# of a function, made after the map of the protocols, so it is destroyed before it at the exit: the
# end of the TCP protocol then locks a destroyed mutex, which aborts the program on macOS. It is left
# alive instead.
set(file include/protocols/tcp.hpp)
file(READ ${file} text)
set(before "static std::mutex& get_pool_mutex() {\n        static std::mutex m;\n        return m;")
set(after "static std::mutex& get_pool_mutex() {\n        static auto *m = new std::mutex;\n        return *m;")
string(FIND "${text}" "${after}" patched)
if (patched EQUAL -1)
    string(FIND "${text}" "${before}" found)
    if (found EQUAL -1)
        message(FATAL_ERROR "patch_mtcl.cmake: ${file} has changed; see if the patch is still needed")
    endif ()
    string(REPLACE "${before}" "${after}" text "${text}")
    file(WRITE ${file} "${text}")
endif ()
