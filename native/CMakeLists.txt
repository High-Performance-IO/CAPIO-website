# The C++ part of capio-tools: CAPIO-CL, and the configuration class of the CAPIO server, behind the
# few C functions of tools.hpp. build.rs builds it.
cmake_minimum_required(VERSION 3.18)
project(capio_tools_native LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CALF_LOG OFF CACHE BOOL "" FORCE)

option(CAPIO_TOOLS_MONITOR "Build what the monitor needs, with libtailscale: it needs Go" OFF)

# The versions of what is wrapped. To move to a newer one, change it here.
set(CAPIO_CL_TAG v2.3.0)
set(CAPIO_COMMIT 74233670d81b6adffd18bb45fcefa3bd30947374)

# Always the versions that CAPIO-CL asks for, not those of the machine
foreach (package tomlplusplus jsoncons yaml-cpp CALF)
    set(CMAKE_DISABLE_FIND_PACKAGE_${package} ON)
endforeach ()

include(FetchContent)
FetchContent_Declare(capio_cl
        GIT_REPOSITORY https://github.com/High-Performance-IO/CAPIO-CL.git
        GIT_TAG ${CAPIO_CL_TAG}
        GIT_SHALLOW ON)
# Only the sources of CAPIO: SOURCE_SUBDIR points nowhere, so that nothing of it is built but what
# is listed below
FetchContent_Declare(capio
        URL https://github.com/High-Performance-IO/capio/archive/${CAPIO_COMMIT}.tar.gz
        DOWNLOAD_EXTRACT_TIMESTAMP ON
        SOURCE_SUBDIR sources-only)
FetchContent_MakeAvailable(capio_cl capio)
# CAPIO-CL 2.2.0 writes its debug log in Release builds too: it would fill a folder where the user is
get_target_property(definitions libcapio_cl COMPILE_DEFINITIONS)
list(REMOVE_ITEM definitions CALF_LOG)
set_target_properties(libcapio_cl PROPERTIES COMPILE_DEFINITIONS "${definitions}")
# What CAPIO-CL fetched, for its folders
FetchContent_GetProperties(calf)
FetchContent_GetProperties(yaml-cpp)

# The configuration class of the server
set(configuration ${capio_SOURCE_DIR}/capio/server/src/runtime_configuration.cpp)
if (EXISTS ${capio_SOURCE_DIR}/capio/server/src/json_writer.cpp) # the class of CAPIO_COMMIT needs it
    list(APPEND configuration ${capio_SOURCE_DIR}/capio/server/src/json_writer.cpp)
endif ()

add_library(capio_tools STATIC tools.cpp ${configuration})
if (CAPIO_TOOLS_MONITOR)
    include(monitor.cmake)
endif ()
target_include_directories(capio_tools PRIVATE
        ${capio_SOURCE_DIR}/capio
        ${capio_SOURCE_DIR}/capio/server/include
        ${calf_SOURCE_DIR}
        ${yaml-cpp_SOURCE_DIR}/include)
# CAPIO_HAS_MPI only makes the help of the options name the MPI backends, and musl has the off64_t
# of CAPIO with _LARGEFILE64_SOURCE
target_compile_definitions(capio_tools PRIVATE
        CAPIO_VERSION="capio-tools" CAPIO_HAS_MPI YAML_CPP_STATIC_DEFINE _LARGEFILE64_SOURCE=1)
if (APPLE)
    # what CAPIO takes from Linux
    target_include_directories(capio_tools PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/darwin)
    target_compile_options(capio_tools PRIVATE -include ${CMAKE_CURRENT_SOURCE_DIR}/darwin/compat.h)
endif ()
target_link_libraries(capio_tools PUBLIC libcapio_cl)
set_target_properties(capio_tools libcapio_cl PROPERTIES
        ARCHIVE_OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/lib)

# The template of the configuration of the server: manual/build.py makes the page of the options from it
add_executable(options_template EXCLUDE_FROM_ALL options_template.cpp ${configuration})
get_target_property(includes capio_tools INCLUDE_DIRECTORIES)
get_target_property(definitions capio_tools COMPILE_DEFINITIONS)
target_include_directories(options_template PRIVATE ${includes})
target_compile_definitions(options_template PRIVATE ${definitions})
get_target_property(options capio_tools COMPILE_OPTIONS)
if (options)
    target_compile_options(options_template PRIVATE ${options})
endif ()
target_link_libraries(options_template PRIVATE libcapio_cl)
