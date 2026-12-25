#ifndef OS_FREESTANDING_STDLIB_H
#define OS_FREESTANDING_STDLIB_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

void *malloc(size_t size);
void free(void *pointer);
void *calloc(size_t count, size_t size);
void *realloc(void *pointer, size_t size);
int atoi(const char *string);
double atof(const char *string);
int abs(int value);
void exit(int status);
int system(const char *command);

#ifdef __cplusplus
}
#endif

#endif
