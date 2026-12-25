# What the monitor needs of CAPIO, libtailscale, which it joins the tailnet with, and MTCL

target_sources(capio_tools PRIVATE monitor.cpp mtcl_client.cpp start_go.cpp
        ${capio_SOURCE_DIR}/capio/server/src/tailnet_identity.cpp
        ${capio_SOURCE_DIR}/capio/server/src/tailnet_node.cpp
        ${capio_SOURCE_DIR}/capio/server/src/tailnet_status.cpp)
# The node of CAPIO discards the logs of libtailscale: the window shows them while the monitor joins
set_source_files_properties(${capio_SOURCE_DIR}/capio/server/src/tailnet_node.cpp PROPERTIES
        COMPILE_DEFINITIONS tailscale_set_logfd=capio_tools_tailscale_set_logfd)

# The versions that CAPIO uses
file(READ ${capio_SOURCE_DIR}/CMakeLists.txt capio_lists)
if (NOT capio_lists MATCHES "tailscale/libtailscale.git[ \t\r\n]+GIT_TAG[ \t]+([0-9a-zA-Z.]+)")
    message(FATAL_ERROR "The CMakeLists.txt of CAPIO does not tell the version of libtailscale")
endif ()
FetchContent_Declare(libtailscale
        URL https://github.com/tailscale/libtailscale/archive/${CMAKE_MATCH_1}.tar.gz
        DOWNLOAD_EXTRACT_TIMESTAMP ON)
FetchContent_MakeAvailable(libtailscale)

if (NOT capio_lists MATCHES "ParaGroup/MTCL[ \t\r\n]+GIT_TAG[ \t]+([0-9a-zA-Z.]+)")
    message(FATAL_ERROR "The CMakeLists.txt of CAPIO does not tell the version of MTCL")
endif ()
# Only headers. SOURCE_SUBDIR points nowhere, so that nothing of it is built
FetchContent_Declare(mtcl
        URL https://github.com/ParaGroup/MTCL/archive/${CMAKE_MATCH_1}.tar.gz
        DOWNLOAD_EXTRACT_TIMESTAMP ON
        PATCH_COMMAND ${CMAKE_COMMAND} -P ${CMAKE_CURRENT_SOURCE_DIR}/patch_mtcl.cmake
        SOURCE_SUBDIR headers-only)
FetchContent_MakeAvailable(mtcl)
target_include_directories(capio_tools SYSTEM PRIVATE ${mtcl_SOURCE_DIR}/include)

find_program(GO_EXECUTABLE go)
if (NOT GO_EXECUTABLE)
    message(FATAL_ERROR "capio-tools joins the tailnet with libtailscale, which needs Go to be built")
endif ()
set(go_archive ${CMAKE_BINARY_DIR}/libtailscale-go.a)
set(tailscale_archive ${CMAKE_BINARY_DIR}/lib/libtailscale.a)
file(MAKE_DIRECTORY ${CMAKE_BINARY_DIR}/lib)
# start_go.cpp tells why its functions to call at the start are moved. On macOS Go starts with the
# program, as the system starts it
if (APPLE)
    set(go_finish ${CMAKE_COMMAND} -E copy ${go_archive} ${tailscale_archive})
else ()
    set(go_finish ${CMAKE_OBJCOPY}
            --rename-section .init_array=capio_go_start,alloc,load,data,contents
            ${go_archive} ${tailscale_archive})
endif ()
add_custom_command(OUTPUT ${tailscale_archive}
        COMMAND ${CMAKE_COMMAND} -E env CGO_ENABLED=1 CC=${CMAKE_C_COMPILER}
        ${GO_EXECUTABLE} build -trimpath -buildmode=c-archive "-ldflags=-s -w" -o ${go_archive} .
        COMMAND ${go_finish}
        DEPENDS ${libtailscale_SOURCE_DIR}/go.mod
        WORKING_DIRECTORY ${libtailscale_SOURCE_DIR}
        COMMENT "Building libtailscale"
        VERBATIM)
add_custom_target(tailscale_archive DEPENDS ${tailscale_archive})
add_dependencies(capio_tools tailscale_archive)
target_include_directories(capio_tools PRIVATE ${libtailscale_SOURCE_DIR})
