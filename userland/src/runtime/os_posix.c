#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include "os_errno.h"
#include "os_file.h"
#include "stdio.h"

int errno;

void os_set_errno_from_error(int64_t error) {
    switch (error) {
        case -2:
            errno = ENOENT;
            break;
        case -5:
            errno = EIO;
            break;
        case -9:
            errno = EBADF;
            break;
        case -12:
            errno = ENOMEM;
            break;
        case -17:
            errno = EEXIST;
            break;
        case -19:
            errno = ENODEV;
            break;
        case -20:
            errno = ENOTDIR;
            break;
        case -21:
            errno = EISDIR;
            break;
        case -22:
            errno = EINVAL;
            break;
        case -28:
            errno = ENOSPC;
            break;
        case -30:
            errno = EROFS;
            break;
        case -38:
            errno = ENOSYS;
            break;
        default:
            errno = EIO;
            break;
    }
}

int mkdir(const char *path, mode_t mode) {
    int64_t result;
    (void)mode;
    if (path == NULL || path[0] == '\0') {
        errno = EINVAL;
        return -1;
    }
    result = os_file_create_directory(path, strlen(path));
    if (result < 0) {
        os_set_errno_from_error(result);
        return -1;
    }
    return 0;
}

int remove(const char *path) {
    errno = path == NULL || path[0] == '\0' ? EINVAL : ENOSYS;
    return -1;
}

int rename(const char *old_path, const char *new_path) {
    errno = old_path == NULL || old_path[0] == '\0'
        || new_path == NULL || new_path[0] == '\0' ? EINVAL : ENOSYS;
    return -1;
}

int system(const char *command) {
    if (command == NULL) {
        return 0;
    }
    errno = ENOSYS;
    return -1;
}
