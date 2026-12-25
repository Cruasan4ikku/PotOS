#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "os_wad_file.h"
#include "w_file.h"

extern void I_Error(char *error, ...) __attribute__((noreturn));
extern wad_file_class_t stdc_wad_file;

typedef struct {
    wad_file_t wad;
    os_wad_file file;
} os_doom_wad_file;

static wad_file_t *os_doom_wad_open(char *path) {
    os_doom_wad_file *result;
    int64_t status;

    if (path == NULL) {
        return NULL;
    }

    result = malloc(sizeof(*result));
    if (result == NULL) {
        return NULL;
    }

    status = os_wad_file_open(path, strlen(path), &result->file);
    if (status < 0) {
        free(result);
        return NULL;
    }

    result->wad.file_class = &stdc_wad_file;
    result->wad.mapped = NULL;
    result->wad.length = result->file.length;
    return &result->wad;
}

static void os_doom_wad_close(wad_file_t *wad) {
    os_doom_wad_file *file;

    if (wad == NULL) {
        I_Error("Doom WAD adapter received a null file to close");
    }

    file = (os_doom_wad_file *)wad;
    if (os_wad_file_close(&file->file) < 0) {
        I_Error("Doom WAD adapter could not close a file");
    }
    free(file);
}

static size_t os_doom_wad_read(
    wad_file_t *wad,
    unsigned int offset,
    void *buffer,
    size_t buffer_length
) {
    os_doom_wad_file *file;
    int64_t result;

    if (wad == NULL) {
        I_Error("Doom WAD adapter received a null file to read");
    }

    file = (os_doom_wad_file *)wad;
    result = os_wad_file_read(&file->file, offset, buffer, buffer_length);
    if (result < 0) {
        I_Error("Doom WAD adapter could not read a file");
    }
    return (size_t)result;
}

wad_file_class_t stdc_wad_file = {
    os_doom_wad_open,
    os_doom_wad_close,
    os_doom_wad_read,
};
