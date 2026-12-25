#include "math.h"
#include <stdlib.h>

double atof(const char *string) {
    const unsigned char *cursor = (const unsigned char *)string;
    int negative = 0;
    int has_digits = 0;
    double value = 0.0;

    while (*cursor == ' ' || (*cursor >= '\t' && *cursor <= '\r')) {
        cursor++;
    }
    if (*cursor == '-' || *cursor == '+') {
        negative = *cursor == '-';
        cursor++;
    }
    while (*cursor >= '0' && *cursor <= '9') {
        has_digits = 1;
        value = value * 10.0 + (double)(*cursor - '0');
        cursor++;
    }
    if (*cursor == '.') {
        double place = 0.1;
        cursor++;
        while (*cursor >= '0' && *cursor <= '9') {
            has_digits = 1;
            value += (double)(*cursor - '0') * place;
            place *= 0.1;
            cursor++;
        }
    }
    if (!has_digits) {
        return 0.0;
    }
    if (*cursor == 'e' || *cursor == 'E') {
        const unsigned char *exponent_start = cursor;
        int exponent_negative;
        unsigned int exponent = 0;
        int exponent_has_digits = 0;

        cursor++;
        exponent_negative = *cursor == '-';
        if (*cursor == '-' || *cursor == '+') {
            cursor++;
        }
        while (*cursor >= '0' && *cursor <= '9') {
            exponent_has_digits = 1;
            if (exponent < 400) {
                exponent = exponent * 10 + (unsigned int)(*cursor - '0');
                if (exponent > 400) {
                    exponent = 400;
                }
            }
            cursor++;
        }
        if (exponent_has_digits) {
            while (exponent > 0) {
                value *= exponent_negative ? 0.1 : 10.0;
                exponent--;
            }
        } else {
            cursor = exponent_start;
        }
    }
    return negative ? -value : value;
}

double atan(double value) {
    double result;
    __asm__ volatile (
        "fldl %1\n\t"
        "fld1\n\t"
        "fpatan\n\t"
        "fstpl %0"
        : "=m"(result)
        : "m"(value)
        : "st"
    );
    return result;
}

double fabs(double value) {
    double result;
    __asm__ volatile (
        "fldl %1\n\t"
        "fabs\n\t"
        "fstpl %0"
        : "=m"(result)
        : "m"(value)
        : "st"
    );
    return result;
}

double sin(double value) {
    double result;
    __asm__ volatile (
        "fldl %1\n\t"
        "fsin\n\t"
        "fstpl %0"
        : "=m"(result)
        : "m"(value)
        : "st"
    );
    return result;
}

double tan(double value) {
    double result;
    __asm__ volatile (
        "fldl %1\n\t"
        "fptan\n\t"
        "fstp %%st(0)\n\t"
        "fstpl %0"
        : "=m"(result)
        : "m"(value)
        : "st"
    );
    return result;
}
