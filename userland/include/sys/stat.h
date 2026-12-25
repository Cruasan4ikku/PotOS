#ifndef OS_FREESTANDING_SYS_STAT_H
#define OS_FREESTANDING_SYS_STAT_H

#include <sys/types.h>

#ifdef __cplusplus
extern "C" {
#endif

int mkdir(const char *path, mode_t mode);

#ifdef __cplusplus
}
#endif

#endif
