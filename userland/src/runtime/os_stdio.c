#include <limits.h>
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "os_file.h"
#include "os_errno.h"
#include "stdio.h"

enum {
    OS_STDIO_READ = 1,
    OS_STDIO_WRITE = 2,
    OS_STDIO_CONSOLE = 3,
};

struct os_FILE {
    uint64_t descriptor;
    uint64_t position;
    unsigned int mode;
    int eof;
    int error;
    int closed;
};

extern int64_t os_console_write(const void *contents, size_t length);

static FILE standard_output = {0, 0, OS_STDIO_CONSOLE, 0, 0, 0};
static FILE standard_error = {0, 0, OS_STDIO_CONSOLE, 0, 0, 0};
FILE *stdin = NULL;
FILE *stdout = &standard_output;
FILE *stderr = &standard_error;

FILE *fopen(const char *path, const char *mode) {
    FILE *stream;
    int64_t descriptor;
    unsigned int stream_mode;

    if (path == NULL || mode == NULL) {
        errno = EINVAL;
        return NULL;
    }

    if (strcmp(mode, "r") == 0 || strcmp(mode, "rb") == 0) {
        stream_mode = OS_STDIO_READ;
    } else if (strcmp(mode, "w") == 0 || strcmp(mode, "wb") == 0) {
        stream_mode = OS_STDIO_WRITE;
    } else {
        errno = EINVAL;
        return NULL;
    }

    stream = malloc(sizeof(*stream));
    if (stream == NULL) {
        errno = ENOMEM;
        return NULL;
    }

    if (stream_mode == OS_STDIO_READ) {
        descriptor = os_file_open(path, strlen(path));
    } else {
        descriptor = os_file_create(path, strlen(path));
    }
    if (descriptor <= 0) {
        os_set_errno_from_error(descriptor);
        free(stream);
        return NULL;
    }

    stream->descriptor = (uint64_t)descriptor;
    stream->position = 0;
    stream->mode = stream_mode;
    stream->eof = 0;
    stream->error = 0;
    stream->closed = 0;
    return stream;
}

int fclose(FILE *stream) {
    int64_t result;

    if (stream == NULL || stream->closed) {
        return EOF;
    }
    if (stream->mode == OS_STDIO_CONSOLE) {
        stream->closed = 1;
        return 0;
    }
    if (stream->descriptor == 0) {
        return EOF;
    }
    result = os_file_close(stream->descriptor);
    if (result < 0) {
        os_set_errno_from_error(result);
        stream->error = 1;
        return EOF;
    }
    stream->descriptor = 0;
    stream->closed = 1;
    free(stream);
    return 0;
}

size_t fread(void *buffer, size_t size, size_t count, FILE *stream) {
    size_t requested;
    size_t total = 0;

    if (size == 0 || count == 0) {
        return 0;
    }
    if (stream == NULL || stream->closed || stream->descriptor == 0
        || stream->mode != OS_STDIO_READ) {
        if (stream != NULL) {
            stream->error = 1;
        }
        return 0;
    }
    if (count > SIZE_MAX / size) {
        stream->error = 1;
        return 0;
    }
    requested = size * count;

    while (total < requested) {
        size_t chunk = requested - total;
        int64_t result;

        if (chunk > OS_FILE_MAX_READ_BYTES) {
            chunk = OS_FILE_MAX_READ_BYTES;
        }
        result = os_file_read(stream->descriptor, (unsigned char *)buffer + total, chunk);
        if (result < 0) {
            stream->error = 1;
            break;
        }
        if (result == 0) {
            stream->eof = 1;
            break;
        }
        if ((uint64_t)result > chunk) {
            stream->error = 1;
            break;
        }
        total += (size_t)result;
        stream->position += (uint64_t)result;
    }
    return total / size;
}

size_t fwrite(const void *buffer, size_t size, size_t count, FILE *stream) {
    size_t requested;
    size_t total = 0;

    if (size == 0 || count == 0) {
        return 0;
    }
    if (stream == NULL || stream->closed
        || (stream->mode != OS_STDIO_WRITE && stream->mode != OS_STDIO_CONSOLE)
        || (stream->mode == OS_STDIO_WRITE && stream->descriptor == 0)) {
        if (stream != NULL) {
            stream->error = 1;
        }
        return 0;
    }
    if (count > SIZE_MAX / size) {
        stream->error = 1;
        return 0;
    }
    requested = size * count;

    while (total < requested) {
        size_t chunk = requested - total;
        int64_t result;

        if (stream->mode == OS_STDIO_CONSOLE) {
            if (chunk > 256) {
                chunk = 256;
            }
        } else if (chunk > OS_FILE_MAX_WRITE_BYTES) {
            chunk = OS_FILE_MAX_WRITE_BYTES;
        }
        if (stream->mode == OS_STDIO_CONSOLE) {
            result = os_console_write((const unsigned char *)buffer + total, chunk);
        } else {
            result = os_file_write(stream->descriptor, (const unsigned char *)buffer + total, chunk);
        }
        if (result < 0) {
            stream->error = 1;
            break;
        }
        if (result == 0 || (uint64_t)result > chunk) {
            stream->error = 1;
            break;
        }
        total += (size_t)result;
        stream->position += (uint64_t)result;
    }
    return total / size;
}

int fseek(FILE *stream, long offset, int origin) {
    uint64_t base;
    uint64_t target;
    int64_t result;

    if (stream == NULL || stream->closed || stream->descriptor == 0
        || stream->mode != OS_STDIO_READ) {
        if (stream != NULL) {
            stream->error = 1;
        }
        return -1;
    }

    switch (origin) {
        case SEEK_SET:
            base = 0;
            break;
        case SEEK_CUR:
            base = stream->position;
            break;
        case SEEK_END:
            result = os_file_size(stream->descriptor);
            if (result < 0) {
                stream->error = 1;
                return -1;
            }
            base = (uint64_t)result;
            break;
        default:
            stream->error = 1;
            return -1;
    }

    if (offset >= 0) {
        uint64_t delta = (uint64_t)offset;
        if (base > UINT64_MAX - delta) {
            stream->error = 1;
            return -1;
        }
        target = base + delta;
    } else {
        uint64_t delta = (uint64_t)(-(offset + 1)) + 1;
        if (delta > base) {
            stream->error = 1;
            return -1;
        }
        target = base - delta;
    }

    result = os_file_seek(stream->descriptor, target);
    if (result < 0) {
        stream->error = 1;
        return -1;
    }
    stream->position = (uint64_t)result;
    stream->eof = 0;
    return 0;
}

long ftell(FILE *stream) {
    if (stream == NULL || stream->closed || stream->position > (uint64_t)LONG_MAX
        || stream->mode == OS_STDIO_CONSOLE) {
        if (stream != NULL) {
            stream->error = 1;
        }
        return -1L;
    }
    return (long)stream->position;
}

int fflush(FILE *stream) {
    return stream == NULL || (!stream->closed && stream->error == 0) ? 0 : EOF;
}

int feof(FILE *stream) {
    return stream != NULL && stream->eof != 0;
}

int ferror(FILE *stream) {
    return stream != NULL && stream->error != 0;
}

void clearerr(FILE *stream) {
    if (stream != NULL) {
        stream->eof = 0;
        stream->error = 0;
    }
}

int fileno(FILE *stream) {
    if (stream == NULL || stream->closed) {
        errno = EBADF;
        return -1;
    }
    if (stream == &standard_output) {
        return 1;
    }
    if (stream == &standard_error) {
        return 2;
    }
    if (stream->descriptor > (uint64_t)INT_MAX) {
        errno = EINVAL;
        return -1;
    }
    return (int)stream->descriptor;
}

int isatty(int descriptor) {
    if (descriptor == 1 || descriptor == 2) {
        return 1;
    }
    errno = descriptor < 0 ? EBADF : ENOTTY;
    return 0;
}
