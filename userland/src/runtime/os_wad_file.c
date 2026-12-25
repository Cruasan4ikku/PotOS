#include "os_file.h"
#include "os_wad_file.h"

int64_t os_wad_file_open(const char *path, size_t path_length, os_wad_file *file) {
    int64_t descriptor;
    int64_t length;

    if (file == 0) {
        return OS_FILE_ERROR_INVALID_ARGUMENT;
    }

    descriptor = os_file_open(path, path_length);
    if (descriptor < 0) {
        return descriptor;
    }

    length = os_file_size((uint64_t)descriptor);
    if (length < 0) {
        int64_t close_result = os_file_close((uint64_t)descriptor);
        return close_result < 0 ? close_result : length;
    }
    if ((uint64_t)length > UINT32_MAX) {
        int64_t close_result = os_file_close((uint64_t)descriptor);
        return close_result < 0 ? close_result : OS_FILE_ERROR_TOO_LARGE;
    }

    file->descriptor = (uint64_t)descriptor;
    file->length = (uint32_t)length;
    return 0;
}

int64_t os_wad_file_read(os_wad_file *file, uint32_t offset, void *output, size_t output_length) {
    size_t available;
    size_t read_length;
    size_t total = 0;
    int64_t result;

    if (file == 0) {
        return OS_FILE_ERROR_INVALID_ARGUMENT;
    }
    if (file->descriptor == 0) {
        return OS_FILE_ERROR_BAD_DESCRIPTOR;
    }
    if (offset > file->length) {
        return OS_FILE_ERROR_INVALID_ARGUMENT;
    }

    available = (size_t)(file->length - offset);
    read_length = output_length < available ? output_length : available;
    if (read_length == 0) {
        return 0;
    }

    result = os_file_seek(file->descriptor, offset);
    if (result < 0) {
        return result;
    }
    while (total < read_length) {
        size_t chunk = read_length - total;
        if (chunk > OS_FILE_MAX_READ_BYTES) {
            chunk = OS_FILE_MAX_READ_BYTES;
        }
        result = os_file_read(file->descriptor, (unsigned char *)output + total, chunk);
        if (result < 0) {
            return total == 0 ? result : (int64_t)total;
        }
        if (result == 0) {
            break;
        }
        total += (size_t)result;
    }
    return (int64_t)total;
}

int64_t os_wad_file_close(os_wad_file *file) {
    int64_t result;

    if (file == 0) {
        return OS_FILE_ERROR_INVALID_ARGUMENT;
    }
    if (file->descriptor == 0) {
        return OS_FILE_ERROR_BAD_DESCRIPTOR;
    }

    result = os_file_close(file->descriptor);
    if (result == 0) {
        file->descriptor = 0;
        file->length = 0;
    }
    return result;
}
