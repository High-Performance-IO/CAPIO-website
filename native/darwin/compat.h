/* What CAPIO and capio-tools take from Linux, on macOS. CMakeLists.txt includes it first in each
 * file. On macOS the types of files are of 64 bits already. */
#ifndef CAPIO_TOOLS_DARWIN_COMPAT_H
#define CAPIO_TOOLS_DARWIN_COMPAT_H

#include <sys/types.h>

typedef off_t off64_t;
typedef ino_t ino64_t;

/* poll tells always when the other end is closed */
#define POLLRDHUP 0
/* the descriptors are closed on exec with fcntl, after they are made */
#define SOCK_CLOEXEC 0
#define HOST_NAME_MAX 255

/* the times of a file, as Linux names them */
#define st_atim st_atimespec
#define st_mtim st_mtimespec
#define st_ctim st_ctimespec

/* Only the storage of the server grows a mapped file, and capio-tools never runs it */
#include <errno.h>
#include <sys/mman.h>
#define MREMAP_MAYMOVE 1
static inline void *mremap(void *old, size_t old_size, size_t new_size, int flags) {
    (void) old, (void) old_size, (void) new_size, (void) flags;
    errno = ENOSYS;
    return MAP_FAILED;
}

#endif
