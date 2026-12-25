#include "os_file.h"
#include "os_wad_file.h"
#include "w_file.h"
#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

extern wad_file_class_t stdc_wad_file;

void I_Error(char *error, ...) {
    (void)error;
    __builtin_trap();
}

void *memcpy(void *destination, const void *source, size_t count);
void *memmove(void *destination, const void *source, size_t count);
void *memset(void *destination, int value, size_t count);
int memcmp(const void *left, const void *right, size_t count);
size_t strlen(const char *string);
int strcmp(const char *left, const char *right);
char *strchr(const char *string, int value);
int strcasecmp(const char *left, const char *right);
int strncasecmp(const char *left, const char *right, size_t maximum);
char *strdup(const char *string);
int tolower(int value);
int toupper(int value);
int atoi(const char *string);
void *malloc(size_t size);
void free(void *pointer);

int c_runtime_c_smoke(void) {
    const char message[] = "C ABI";
    char copied[16] = {0};
    if (((uintptr_t)__builtin_frame_address(0) & 0xF) != 0) {
        return 19;
    }
    if (memcpy(copied, message, sizeof(message)) != copied) {
        return 1;
    }
    if (strlen(copied) != 5 || strcmp(copied, message) != 0) {
        return 2;
    }
    if (strchr(copied, 'A') != copied + 2) {
        return 3;
    }

    char overlap[] = "abcde";
    if (memmove(overlap + 1, overlap, 4) != overlap + 1) {
        return 4;
    }
    if (memcmp(overlap, "aabcd", sizeof(overlap)) != 0) {
        return 5;
    }
    if (memset(copied, 'x', 3) != copied
        || copied[0] != 'x'
        || copied[1] != 'x'
        || copied[2] != 'x'
        || copied[3] != 'B') {
        return 6;
    }
    if (strcasecmp("Doom", "dOOM") != 0
        || strcasecmp("Doom", "doomx") >= 0
        || strncasecmp("Doom!", "dOOM?", 4) != 0
        || strncasecmp("Doom!", "dOOM?", 5) >= 0) {
        return 7;
    }
    if (tolower('D') != 'd'
        || tolower('d') != 'd'
        || tolower(-1) != -1
        || toupper('d') != 'D'
        || toupper('D') != 'D') {
        return 8;
    }
    if (!isalnum('D')
        || !isalnum('7')
        || !isalpha('D')
        || !iscntrl('\n')
        || !isdigit('7')
        || !isgraph('!')
        || !islower('d')
        || !isprint(' ')
        || !ispunct('!')
        || !isspace('\t')
        || !isupper('D')
        || !isxdigit('f')
        || isalpha(0x80)
        || isdigit(EOF)
        || isprint(0x7f)) {
        return 11;
    }
    if (atoi(" \t-214") != -214
        || atoi("+38rest") != 38
        || atoi("no digits") != 0
        || atoi("-2147483648") != (-2147483647 - 1)) {
        return 9;
    }
    if (abs(-42) != 42 || abs(17) != 17) {
        return 12;
    }
    if (abs(-1) != 1) {
        return 14;
    }
    if (mkdir("CPOSIX", 0755) != 0
        || mkdir("CPOSIX", 0755) != -1
        || errno != EEXIST) {
        return 15;
    }
    if (system(NULL) != 0
        || system("not-executed") != -1
        || errno != ENOSYS) {
        return 16;
    }
    if (remove("SAVE.DAT") != -1
        || errno != ENOSYS
        || rename("TEMP.DAT", "SAVE.DAT") != -1
        || errno != ENOSYS) {
        return 17;
    }
    if (fileno(stdout) != 1
        || fileno(stderr) != 2
        || isatty(1) != 1
        || isatty(99) != 0
        || errno != ENOTTY) {
        return 18;
    }

    char *duplicate = strdup(message);
    if (duplicate == 0 || strcmp(duplicate, message) != 0 || duplicate == message) {
        free(duplicate);
        return 10;
    }
    free(duplicate);
    return 0;
}

int c_runtime_file_smoke(void) {
    static const char path[] = "CRTFILE.BIN";
    static const char expected[] = "C file bridge";
    char contents[sizeof(expected)] = {0};
    char section[4] = {0};

    int64_t descriptor = os_file_open(path, sizeof(path) - 1);
    if (descriptor <= 0) {
        return 1;
    }
    if (os_file_size((uint64_t)descriptor) != (int64_t)(sizeof(expected) - 1)) {
        os_file_close((uint64_t)descriptor);
        return 2;
    }
    if (os_file_read((uint64_t)descriptor, contents, sizeof(expected) - 1)
            != (int64_t)(sizeof(expected) - 1)
        || strcmp(contents, expected) != 0) {
        os_file_close((uint64_t)descriptor);
        return 3;
    }
    if (os_file_seek((uint64_t)descriptor, 2) != 2
        || os_file_read((uint64_t)descriptor, section, sizeof(section))
            != (int64_t)sizeof(section)
        || memcmp(section, "file", sizeof(section)) != 0) {
        os_file_close((uint64_t)descriptor);
        return 4;
    }
    if (os_file_seek((uint64_t)descriptor, (uint64_t)-1) >= 0) {
        os_file_close((uint64_t)descriptor);
        return 5;
    }
    if (os_file_close((uint64_t)descriptor) != 0) {
        return 6;
    }
    if (os_file_close((uint64_t)descriptor) >= 0) {
        return 7;
    }

    static const char wad_path[] = "CRT.WAD";
    static const char wad_payload[] = "DEMO";
    os_wad_file wad = {0, 0};
    char lump[sizeof(wad_payload) - 1] = {0};
    if (os_wad_file_open(wad_path, sizeof(wad_path) - 1, &wad) != 0) {
        return 8;
    }
    if (wad.length != 32) {
        os_wad_file_close(&wad);
        return 9;
    }
    if (os_wad_file_read(&wad, 12, lump, sizeof(lump)) != (int64_t)sizeof(lump)) {
        os_wad_file_close(&wad);
        return 10;
    }
    if (memcmp(lump, wad_payload, sizeof(lump)) != 0) {
        os_wad_file_close(&wad);
        return 11;
    }
    if (os_wad_file_read(&wad, wad.length + 1, lump, sizeof(lump)) >= 0) {
        os_wad_file_close(&wad);
        return 12;
    }
    if (os_wad_file_close(&wad) != 0 || wad.descriptor != 0 || wad.length != 0) {
        return 13;
    }

    static const char large_path[] = "CRTBIG.BIN";
    char *large_contents = malloc(4100);
    if (large_contents == 0) {
        return 14;
    }
    if (os_wad_file_open(large_path, sizeof(large_path) - 1, &wad) != 0) {
        free(large_contents);
        return 15;
    }
    if (os_wad_file_read(&wad, 0, large_contents, 4100) != 4100) {
        os_wad_file_close(&wad);
        free(large_contents);
        return 16;
    }
    if (large_contents[0] != 0x5A
        || large_contents[4095] != 0x5A
        || (unsigned char)large_contents[4096] != 0xA5
        || (unsigned char)large_contents[4099] != 0xA5) {
        os_wad_file_close(&wad);
        free(large_contents);
        return 17;
    }
    if (os_wad_file_close(&wad) != 0) {
        free(large_contents);
        return 18;
    }
    free(large_contents);

    static char engine_wad_path[] = "CRT.WAD";
    wad_file_t *engine_wad = stdc_wad_file.OpenFile(engine_wad_path);
    if (engine_wad == NULL || engine_wad->mapped != NULL || engine_wad->length != 32) {
        if (engine_wad != NULL) {
            stdc_wad_file.CloseFile(engine_wad);
        }
        return 19;
    }
    char engine_lump[sizeof(wad_payload) - 1] = {0};
    if (stdc_wad_file.Read(engine_wad, 12, engine_lump, sizeof(engine_lump))
            != sizeof(engine_lump)
        || memcmp(engine_lump, wad_payload, sizeof(engine_lump)) != 0) {
        stdc_wad_file.CloseFile(engine_wad);
        return 20;
    }
    stdc_wad_file.CloseFile(engine_wad);

    static char engine_large_path[] = "CRTBIG.BIN";
    engine_wad = stdc_wad_file.OpenFile(engine_large_path);
    if (engine_wad == NULL) {
        return 21;
    }
    unsigned char engine_large_contents[5] = {0};
    if (stdc_wad_file.Read(engine_wad, 4095, engine_large_contents, sizeof(engine_large_contents))
            != sizeof(engine_large_contents)
        || engine_large_contents[0] != 0x5A
        || engine_large_contents[1] != 0xA5
        || engine_large_contents[4] != 0xA5) {
        stdc_wad_file.CloseFile(engine_wad);
        return 22;
    }
    stdc_wad_file.CloseFile(engine_wad);

    static const char write_path[] = "CWRITE.BIN";
    unsigned char *write_contents = malloc(4100);
    if (write_contents == NULL) {
        return 40;
    }
    for (size_t index = 0; index < 4100; index++) {
        write_contents[index] = (unsigned char)(index * 37 + 11);
    }

    int64_t write_descriptor = os_file_create(write_path, sizeof(write_path) - 1);
    if (write_descriptor <= 0) {
        free(write_contents);
        return 41;
    }
    size_t written = 0;
    while (written < 4100) {
        size_t request = 4100 - written;
        if (request > OS_FILE_MAX_WRITE_BYTES) {
            request = OS_FILE_MAX_WRITE_BYTES;
        }
        int64_t count = os_file_write(write_descriptor, write_contents + written, request);
        if (count <= 0 || (uint64_t)count > request) {
            os_file_close((uint64_t)write_descriptor);
            free(write_contents);
            return 42;
        }
        written += (size_t)count;
    }
    if (os_file_close((uint64_t)write_descriptor) != 0) {
        free(write_contents);
        return 43;
    }

    int64_t read_descriptor = os_file_open(write_path, sizeof(write_path) - 1);
    if (read_descriptor <= 0) {
        free(write_contents);
        return 44;
    }
    if (os_file_size((uint64_t)read_descriptor) != 4100) {
        os_file_close((uint64_t)read_descriptor);
        free(write_contents);
        return 45;
    }
    unsigned char read_contents[4100] = {0};
    size_t read_total = 0;
    while (read_total < sizeof(read_contents)) {
        size_t request = sizeof(read_contents) - read_total;
        if (request > OS_FILE_MAX_READ_BYTES) {
            request = OS_FILE_MAX_READ_BYTES;
        }
        int64_t count = os_file_read(
            (uint64_t)read_descriptor,
            read_contents + read_total,
            request
        );
        if (count <= 0 || (uint64_t)count > request) {
            os_file_close((uint64_t)read_descriptor);
            free(write_contents);
            return 46;
        }
        read_total += (size_t)count;
    }
    if (memcmp(read_contents, write_contents, sizeof(read_contents)) != 0) {
        os_file_close((uint64_t)read_descriptor);
        free(write_contents);
        return 47;
    }
    if (os_file_close((uint64_t)read_descriptor) != 0) {
        free(write_contents);
        return 48;
    }
    if (os_file_write((uint64_t)write_descriptor, write_contents, 1) >= 0) {
        free(write_contents);
        return 49;
    }
    free(write_contents);
    return 0;
}
