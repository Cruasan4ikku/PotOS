#include <stdint.h>

#include <errno.h>
#include "stdio.h"
#include "string.h"

int c_runtime_stdio_smoke(void) {
    static const char path[] = "CSTDIO.BIN";
    unsigned char contents[4100];
    FILE *stream;

    if (fopen("MISSING.TXT", "r") != NULL || errno != ENOENT) {
        return 26;
    }

    for (size_t index = 0; index < sizeof(contents); index++) {
        contents[index] = (unsigned char)(index * 19 + 7);
    }

    stream = fopen(path, "wb");
    if (stream == NULL) {
        return 1;
    }
    if (fwrite(contents, SIZE_MAX, 2, stream) != 0 || !ferror(stream)) {
        fclose(stream);
        return 19;
    }
    clearerr(stream);
    if (fwrite(contents, 1, sizeof(contents), stream) != sizeof(contents)
        || ftell(stream) != (long)sizeof(contents)
        || ferror(stream)) {
        fclose(stream);
        return 2;
    }
    if (fflush(stream) != 0) {
        fclose(stream);
        return 3;
    }
    if (fclose(stream) != 0) {
        return 4;
    }

    stream = fopen(path, "rb");
    if (stream == NULL) {
        return 5;
    }
    if (fread(contents, SIZE_MAX, 2, stream) != 0 || !ferror(stream)) {
        fclose(stream);
        return 20;
    }
    clearerr(stream);
    if (fseek(stream, 0, SEEK_END) != 0 || ftell(stream) != (long)sizeof(contents)) {
        fclose(stream);
        return 6;
    }
    if (fseek(stream, -5, SEEK_END) != 0) {
        fclose(stream);
        return 7;
    }

    unsigned char tail[5] = {0};
    if (fread(tail, 1, sizeof(tail), stream) != sizeof(tail)
        || ferror(stream)
        || feof(stream)) {
        fclose(stream);
        return 8;
    }
    if (memcmp(tail, contents + sizeof(contents) - sizeof(tail), sizeof(tail)) != 0) {
        fclose(stream);
        return 9;
    }
    if (fread(tail, 1, 1, stream) != 0 || !feof(stream)) {
        fclose(stream);
        return 10;
    }
    clearerr(stream);
    if (feof(stream) || ferror(stream)) {
        fclose(stream);
        return 11;
    }
    if (fseek(stream, -1, SEEK_SET) == 0 || !ferror(stream)) {
        fclose(stream);
        return 12;
    }
    clearerr(stream);
    if (fseek(stream, 0, SEEK_SET) != 0) {
        fclose(stream);
        return 13;
    }
    unsigned char prefix[8] = {0};
    if (fread(prefix, 1, sizeof(prefix), stream) != sizeof(prefix)
        || memcmp(prefix, contents, sizeof(prefix)) != 0) {
        fclose(stream);
        return 14;
    }
    if (fclose(stream) != 0) {
        return 15;
    }

    stream = fopen(path, "wb");
    if (stream == NULL) {
        return 16;
    }
    if (fread(prefix, 1, 1, stream) != 0 || !ferror(stream)) {
        fclose(stream);
        return 17;
    }
    if (fclose(stream) != 0) {
        return 18;
    }

    int signed_value = 0;
    unsigned int hex_value = 0;
    unsigned int octal_value = 0;
    int automatic_base_value = 0;
    if (sscanf(" -42 0x2a 077 19tail", "%d %x %o %i",
            &signed_value, &hex_value, &octal_value, &automatic_base_value) != 4
        || signed_value != -42
        || hex_value != 0x2A
        || octal_value != 077
        || automatic_base_value != 19) {
        return 21;
    }

    char formatted[64] = {0};
    int formatted_count = snprintf(
        formatted,
        sizeof(formatted),
        "%s:%+05d:%#06x:%.3s:%%",
        "port",
        signed_value,
        hex_value,
        "hello"
    );
    if (formatted_count < 0
        || strcmp(formatted, "port:-0042:0x002a:hel:%") != 0
        || formatted_count != (int)strlen("port:-0042:0x002a:hel:%")) {
        return 22;
    }

    if (printf("stdio-format:%d/%x\n", signed_value, hex_value) != 20) {
        return 23;
    }
    if (fprintf(stderr, "stdio-error:%s\n", "ok") != 15) {
        return 24;
    }
    if (fputs("stdio-put:", stdout) == EOF
        || putchar('x') != 'x'
        || puts("") == EOF) {
        return 25;
    }
    return 0;
}
