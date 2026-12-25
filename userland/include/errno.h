#ifndef OS_FREESTANDING_ERRNO_H
#define OS_FREESTANDING_ERRNO_H

#ifdef __cplusplus
extern "C" {
#endif

extern int errno;

#ifdef __cplusplus
}
#endif

#define EACCES 13
#define EBADF 9
#define EEXIST 17
#define EINVAL 22
#define EIO 5
#define EISDIR 21
#define ENODEV 19
#define ENOENT 2
#define ENOMEM 12
#define ENOSPC 28
#define ENOSYS 38
#define ENOTDIR 20
#define ENOTTY 25
#define EROFS 30

#endif
