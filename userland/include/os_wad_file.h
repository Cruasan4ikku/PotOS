#ifndef OS_WAD_FILE_H
#define OS_WAD_FILE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    uint64_t descriptor;
    uint32_t length;
} os_wad_file;

/* Reads are bounded by the opened file length and return a byte count or a negative OS error. */
int64_t os_wad_file_open(const char *path, size_t path_length, os_wad_file *file);
int64_t os_wad_file_read(os_wad_file *file, uint32_t offset, void *output, size_t output_length);
int64_t os_wad_file_close(os_wad_file *file);

#ifdef __cplusplus
}
#endif

#endif
