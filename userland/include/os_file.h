#ifndef OS_FILE_H
#define OS_FILE_H

#include <stddef.h>
#include <stdint.h>

#define OS_FILE_MAX_READ_BYTES 4096u
#define OS_FILE_MAX_WRITE_BYTES 4096u
#define OS_FILE_ERROR_TOO_LARGE (-7)
#define OS_FILE_ERROR_BAD_DESCRIPTOR (-9)
#define OS_FILE_ERROR_INVALID_ARGUMENT (-22)

#ifdef __cplusplus
extern "C" {
#endif

/* Success returns a nonnegative value; failures return a negative OS ABI error.
   Read handles are opened with os_file_open; create handles truncate or create
   a file and accept append-only writes. Each transfer call has a 4096-byte
   maximum and may complete partially. */
int64_t os_file_open(const char *path, size_t path_length);
int64_t os_file_create(const char *path, size_t path_length);
int64_t os_file_create_directory(const char *path, size_t path_length);
int64_t os_file_read(uint64_t descriptor, void *output, size_t output_capacity);
int64_t os_file_write(uint64_t descriptor, const void *contents, size_t contents_length);
int64_t os_file_seek(uint64_t descriptor, uint64_t offset);
int64_t os_file_size(uint64_t descriptor);
int64_t os_file_close(uint64_t descriptor);

#ifdef __cplusplus
}
#endif

#endif
