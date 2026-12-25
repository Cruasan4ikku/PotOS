#include <limits.h>
#include <stdint.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

#include "stdio.h"

typedef struct {
    char *buffer;
    size_t capacity;
    size_t count;
    int failed;
} format_output;

typedef enum {
    FORMAT_LENGTH_DEFAULT,
    FORMAT_LENGTH_HH,
    FORMAT_LENGTH_H,
    FORMAT_LENGTH_L,
    FORMAT_LENGTH_LL,
    FORMAT_LENGTH_Z,
    FORMAT_LENGTH_T,
    FORMAT_LENGTH_J,
    FORMAT_LENGTH_CAP_L,
} format_length;

static void output_char(format_output *output, char value) {
    if (output->count >= INT_MAX) {
        output->failed = 1;
        return;
    }
    if (output->buffer != NULL && output->count < output->capacity) {
        output->buffer[output->count] = value;
    }
    output->count++;
}

static void output_repeat(format_output *output, char value, size_t count) {
    if (count > (size_t)INT_MAX - output->count) {
        output->failed = 1;
        return;
    }
    if (output->buffer != NULL && output->count < output->capacity) {
        size_t available = output->capacity - output->count;
        size_t write_count = count < available ? count : available;
        for (size_t index = 0; index < write_count; index++) {
            output->buffer[output->count + index] = value;
        }
    }
    output->count += count;
}

static void output_bytes(format_output *output, const char *bytes, size_t length) {
    for (size_t index = 0; index < length && !output->failed; index++) {
        output_char(output, bytes[index]);
    }
}

static void output_field(
    format_output *output,
    const char *bytes,
    size_t length,
    int width,
    int left,
    int zero,
    size_t prefix_length
) {
    size_t padding = width > 0 && (size_t)width > length ? (size_t)width - length : 0;
    if (!left && !zero) {
        output_repeat(output, ' ', padding);
    }
    if (!left && zero) {
        output_bytes(output, bytes, prefix_length);
        output_repeat(output, '0', padding);
        output_bytes(output, bytes + prefix_length, length - prefix_length);
    } else {
        output_bytes(output, bytes, length);
        if (left) {
            output_repeat(output, ' ', padding);
        }
    }
}

static void output_integer(
    format_output *output,
    uint64_t value,
    int negative,
    unsigned int base,
    int uppercase,
    int width,
    int precision,
    int left,
    int plus,
    int space,
    int alternate,
    int zero,
    int pointer
) {
    char reverse[64];
    char prefix_text[3];
    size_t digits = 0;
    size_t prefix = 0;
    size_t minimum_digits;
    size_t zeroes;
    size_t length;
    size_t padding;
    const char *alphabet = uppercase ? "0123456789ABCDEF" : "0123456789abcdef";

    if (value != 0 || precision != 0) {
        do {
            reverse[digits++] = alphabet[value % base];
            value /= base;
        } while (value != 0);
    }

    if (negative) {
        prefix_text[prefix++] = '-';
    } else if (plus) {
        prefix_text[prefix++] = '+';
    } else if (space) {
        prefix_text[prefix++] = ' ';
    }

    if (pointer || (alternate && base == 16 && digits != 0)) {
        prefix_text[prefix++] = '0';
        prefix_text[prefix++] = uppercase ? 'X' : 'x';
    }

    minimum_digits = precision > 0 ? (size_t)precision : 0;
    if (minimum_digits < digits) {
        minimum_digits = digits;
    }
    if (alternate && base == 8
        && (digits == 0 || reverse[digits - 1] != '0')
        && minimum_digits == digits) {
        minimum_digits++;
    }
    zeroes = minimum_digits - digits;
    length = prefix + minimum_digits;
    padding = width > 0 && (size_t)width > length ? (size_t)width - length : 0;
    if (zero && precision < 0 && !left) {
        zeroes += padding;
        padding = 0;
    }

    if (!left) {
        output_repeat(output, ' ', padding);
    }
    output_bytes(output, prefix_text, prefix);
    output_repeat(output, '0', zeroes);
    for (size_t index = 0; index < digits; index++) {
        output_char(output, reverse[digits - index - 1]);
    }
    if (left) {
        output_repeat(output, ' ', padding);
    }
}

static int parse_number(const char **cursor, int *value) {
    int number = 0;
    const char *start = *cursor;
    while (**cursor >= '0' && **cursor <= '9') {
        int digit = **cursor - '0';
        if (number > (INT_MAX - digit) / 10) {
            return 0;
        }
        number = number * 10 + digit;
        (*cursor)++;
    }
    *value = number;
    return *cursor != start;
}

static int format_string(
    format_output *output,
    const char *text,
    int width,
    int precision,
    int left
) {
    size_t length = 0;
    if (text == NULL) {
        text = "(null)";
    }
    while (text[length] != '\0' && (precision < 0 || length < (size_t)precision)) {
        length++;
    }
    output_field(output, text, length, width, left, 0, 0);
    return !output->failed;
}

static int format_float(
    format_output *output,
    double value,
    int width,
    int precision,
    int left,
    int plus,
    int space,
    int alternate,
    int zero
) {
    char field[64];
    size_t length = 0;
    size_t prefix = 0;
    uint64_t integer;
    uint64_t scale = 1;
    uint64_t fractional;
    double magnitude;

    if (value != value) {
        return format_string(output, "nan", width, -1, left);
    }
    if (value > 9007199254740991.0 || value < -9007199254740991.0) {
        return 0;
    }
    if (precision < 0) {
        precision = 6;
    }
    if (precision > 9) {
        return 0;
    }
    for (int index = 0; index < precision; index++) {
        scale *= 10;
    }

    int negative = value < 0.0;
    magnitude = negative ? -value : value;
    integer = (uint64_t)magnitude;
    fractional = (uint64_t)((magnitude - (double)integer) * (double)scale + 0.5);
    if (fractional >= scale && scale != 0) {
        integer++;
        fractional -= scale;
    }

    if (negative) {
        field[prefix++] = '-';
    } else if (plus) {
        field[prefix++] = '+';
    } else if (space) {
        field[prefix++] = ' ';
    }
    char reverse[32];
    size_t digits = 0;
    do {
        reverse[digits++] = (char)('0' + integer % 10);
        integer /= 10;
    } while (integer != 0);
    while (digits > 0) {
        field[length + prefix++] = reverse[--digits];
    }
    length = prefix;
    if (precision > 0 || alternate) {
        field[length++] = '.';
    }
    for (int index = precision - 1; index >= 0; index--) {
        field[length + (size_t)index] = (char)('0' + fractional % 10);
        fractional /= 10;
    }
    length += (size_t)precision;

    size_t padding = width > 0 && (size_t)width > length ? (size_t)width - length : 0;
    if (!left && !zero) {
        output_repeat(output, ' ', padding);
    }
    if (!left && zero) {
        output_bytes(output, field, prefix);
        output_repeat(output, '0', padding);
        output_bytes(output, field + prefix, length - prefix);
    } else {
        output_bytes(output, field, length);
        if (left) {
            output_repeat(output, ' ', padding);
        }
    }
    return !output->failed;
}

static int format_to_buffer(
    char *buffer,
    size_t size,
    const char *format,
    va_list arguments
) {
    format_output output = {buffer, size == 0 ? 0 : size - 1, 0, 0};
    const char *cursor = format;

    if (format == NULL || (size > 0 && buffer == NULL)) {
        return -1;
    }

    while (*cursor != '\0' && !output.failed) {
        if (*cursor != '%') {
            output_char(&output, *cursor++);
            continue;
        }
        cursor++;
        if (*cursor == '%') {
            output_char(&output, *cursor++);
            continue;
        }

        int left = 0;
        int plus = 0;
        int space = 0;
        int alternate = 0;
        int zero = 0;
        for (;;) {
            if (*cursor == '-') {
                left = 1;
            } else if (*cursor == '+') {
                plus = 1;
            } else if (*cursor == ' ') {
                space = 1;
            } else if (*cursor == '#') {
                alternate = 1;
            } else if (*cursor == '0') {
                zero = 1;
            } else {
                break;
            }
            cursor++;
        }

        int width = 0;
        if (*cursor == '*') {
            width = va_arg(arguments, int);
            cursor++;
            if (width < 0) {
                if (width == INT_MIN) {
                    output.failed = 1;
                    break;
                }
                left = 1;
                width = -width;
            }
        } else if (*cursor >= '0' && *cursor <= '9') {
            if (!parse_number(&cursor, &width)) {
                output.failed = 1;
                break;
            }
        }

        int precision = -1;
        if (*cursor == '.') {
            cursor++;
            precision = 0;
            if (*cursor == '*') {
                precision = va_arg(arguments, int);
                cursor++;
                if (precision < 0) {
                    precision = -1;
                }
            } else if (*cursor >= '0' && *cursor <= '9') {
                if (!parse_number(&cursor, &precision)) {
                    output.failed = 1;
                    break;
                }
            }
        }

        format_length length = FORMAT_LENGTH_DEFAULT;
        if (*cursor == 'h') {
            cursor++;
            length = *cursor == 'h' ? (cursor++, FORMAT_LENGTH_HH) : FORMAT_LENGTH_H;
        } else if (*cursor == 'l') {
            cursor++;
            length = *cursor == 'l' ? (cursor++, FORMAT_LENGTH_LL) : FORMAT_LENGTH_L;
        } else if (*cursor == 'z') {
            cursor++;
            length = FORMAT_LENGTH_Z;
        } else if (*cursor == 't') {
            cursor++;
            length = FORMAT_LENGTH_T;
        } else if (*cursor == 'j') {
            cursor++;
            length = FORMAT_LENGTH_J;
        } else if (*cursor == 'L') {
            cursor++;
            length = FORMAT_LENGTH_CAP_L;
        }

        char conversion = *cursor;
        if (conversion == '\0') {
            output.failed = 1;
            break;
        }
        cursor++;

        if (conversion == 's') {
            if (length != FORMAT_LENGTH_DEFAULT) {
                output.failed = 1;
                break;
            }
            format_string(&output, va_arg(arguments, const char *), width, precision, left);
        } else if (conversion == 'c') {
            char character = (char)va_arg(arguments, int);
            size_t padding = width > 1 ? (size_t)(width - 1) : 0;
            if (!left) {
                output_repeat(&output, ' ', padding);
            }
            output_char(&output, character);
            if (left) {
                output_repeat(&output, ' ', padding);
            }
        } else if (conversion == 'd' || conversion == 'i') {
            int64_t value;
            switch (length) {
                case FORMAT_LENGTH_DEFAULT:
                    value = va_arg(arguments, int);
                    break;
                case FORMAT_LENGTH_HH:
                    value = (signed char)va_arg(arguments, int);
                    break;
                case FORMAT_LENGTH_H:
                    value = (short)va_arg(arguments, int);
                    break;
                case FORMAT_LENGTH_L:
                    value = va_arg(arguments, long);
                    break;
                case FORMAT_LENGTH_LL:
                    value = va_arg(arguments, long long);
                    break;
                case FORMAT_LENGTH_Z:
                case FORMAT_LENGTH_T:
                    value = va_arg(arguments, ptrdiff_t);
                    break;
                case FORMAT_LENGTH_J:
                    value = va_arg(arguments, intmax_t);
                    break;
                default:
                    output.failed = 1;
                    continue;
            }
            int negative = value < 0;
            uint64_t magnitude = negative
                ? (uint64_t)(-(value + 1)) + 1
                : (uint64_t)value;
            output_integer(
                &output, magnitude, negative, 10, 0, width, precision, left,
                plus, space, 0, zero, 0
            );
        } else if (conversion == 'u' || conversion == 'o'
            || conversion == 'x' || conversion == 'X') {
            uint64_t value;
            switch (length) {
                case FORMAT_LENGTH_DEFAULT:
                    value = va_arg(arguments, unsigned int);
                    break;
                case FORMAT_LENGTH_HH:
                    value = (unsigned char)va_arg(arguments, int);
                    break;
                case FORMAT_LENGTH_H:
                    value = (unsigned short)va_arg(arguments, int);
                    break;
                case FORMAT_LENGTH_L:
                    value = va_arg(arguments, unsigned long);
                    break;
                case FORMAT_LENGTH_LL:
                    value = va_arg(arguments, unsigned long long);
                    break;
                case FORMAT_LENGTH_Z:
                case FORMAT_LENGTH_T:
                    value = va_arg(arguments, size_t);
                    break;
                case FORMAT_LENGTH_J:
                    value = va_arg(arguments, uintmax_t);
                    break;
                default:
                    output.failed = 1;
                    continue;
            }
            unsigned int base = conversion == 'o' ? 8
                : (conversion == 'x' || conversion == 'X') ? 16 : 10;
            output_integer(
                &output, value, 0, base, conversion == 'X', width, precision,
                left, 0, 0, alternate, zero, 0
            );
        } else if (conversion == 'p') {
            if (length != FORMAT_LENGTH_DEFAULT) {
                output.failed = 1;
                continue;
            }
            output_integer(
                &output, (uintptr_t)va_arg(arguments, void *), 0, 16, 0,
                width, precision, left, 0, 0, 0, zero, 1
            );
        } else if (conversion == 'f' || conversion == 'F') {
            if (length == FORMAT_LENGTH_CAP_L) {
                output.failed = 1;
                continue;
            }
            if (!format_float(
                    &output, va_arg(arguments, double), width, precision,
                    left, plus, space, alternate, zero
                )) {
                output.failed = 1;
            }
        } else if (conversion == 'n') {
            int count = (int)output.count;
            switch (length) {
                case FORMAT_LENGTH_DEFAULT:
                    *va_arg(arguments, int *) = count;
                    break;
                case FORMAT_LENGTH_HH:
                    *va_arg(arguments, signed char *) = (signed char)count;
                    break;
                case FORMAT_LENGTH_H:
                    *va_arg(arguments, short *) = (short)count;
                    break;
                case FORMAT_LENGTH_L:
                    *va_arg(arguments, long *) = count;
                    break;
                case FORMAT_LENGTH_LL:
                    *va_arg(arguments, long long *) = count;
                    break;
                case FORMAT_LENGTH_Z:
                    *va_arg(arguments, size_t *) = (size_t)count;
                    break;
                case FORMAT_LENGTH_T:
                    *va_arg(arguments, ptrdiff_t *) = (ptrdiff_t)count;
                    break;
                case FORMAT_LENGTH_J:
                    *va_arg(arguments, intmax_t *) = count;
                    break;
                default:
                    output.failed = 1;
                    break;
            }
        } else {
            output.failed = 1;
        }
    }

    if (buffer != NULL && size > 0) {
        size_t terminator = output.count < size ? output.count : size - 1;
        buffer[terminator] = '\0';
    }
    return output.failed ? -1 : (int)output.count;
}

int vsnprintf(char *buffer, size_t size, const char *format, va_list arguments) {
    return format_to_buffer(buffer, size, format, arguments);
}

int snprintf(char *buffer, size_t size, const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int result = vsnprintf(buffer, size, format, arguments);
    va_end(arguments);
    return result;
}

int vfprintf(FILE *stream, const char *format, va_list arguments) {
    va_list count_arguments;
    va_list format_arguments;
    va_copy(count_arguments, arguments);
    int length = vsnprintf(NULL, 0, format, count_arguments);
    va_end(count_arguments);
    if (length < 0) {
        return EOF;
    }

    char *buffer = malloc((size_t)length + 1);
    if (buffer == NULL) {
        return EOF;
    }
    va_copy(format_arguments, arguments);
    int rendered = vsnprintf(buffer, (size_t)length + 1, format, format_arguments);
    va_end(format_arguments);
    if (rendered != length || fwrite(buffer, 1, (size_t)length, stream) != (size_t)length) {
        free(buffer);
        return EOF;
    }
    free(buffer);
    return length;
}

int fprintf(FILE *stream, const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int result = vfprintf(stream, format, arguments);
    va_end(arguments);
    return result;
}

int vprintf(const char *format, va_list arguments) {
    return vfprintf(stdout, format, arguments);
}

int printf(const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int result = vprintf(format, arguments);
    va_end(arguments);
    return result;
}

int fputs(const char *string, FILE *stream) {
    size_t length = strlen(string);
    if (fwrite(string, 1, length, stream) != length) {
        return EOF;
    }
    return 0;
}

int puts(const char *string) {
    if (fputs(string, stdout) == EOF || putchar('\n') == EOF) {
        return EOF;
    }
    return 0;
}

int putchar(int character) {
    unsigned char byte = (unsigned char)character;
    return fwrite(&byte, 1, 1, stdout) == 1 ? byte : EOF;
}

static int input_space(char value) {
    return value == ' ' || value == '\t' || value == '\n'
        || value == '\r' || value == '\v' || value == '\f';
}

static int input_digit(char value) {
    if (value >= '0' && value <= '9') {
        return value - '0';
    }
    if (value >= 'a' && value <= 'f') {
        return value - 'a' + 10;
    }
    if (value >= 'A' && value <= 'F') {
        return value - 'A' + 10;
    }
    return -1;
}

static int scan_integer(
    const char *input,
    size_t *position,
    int width,
    unsigned int base,
    int auto_base,
    int *negative,
    uint64_t *value
) {
    size_t start = *position;
    size_t end = start + (size_t)width;
    if (end < start) {
        end = SIZE_MAX;
    }
    int sign = 1;
    if (*position < end && (input[*position] == '+' || input[*position] == '-')) {
        if (input[*position] == '-') {
            sign = -1;
        }
        (*position)++;
    }
    if (auto_base) {
        if (*position + 1 < end && input[*position] == '0'
            && (input[*position + 1] == 'x' || input[*position + 1] == 'X')) {
            base = 16;
            *position += 2;
        } else if (*position < end && input[*position] == '0') {
            base = 8;
        } else {
            base = 10;
        }
    } else if (base == 16 && *position + 1 < end && input[*position] == '0'
        && (input[*position + 1] == 'x' || input[*position + 1] == 'X')) {
        *position += 2;
    }

    size_t digits = 0;
    uint64_t parsed = 0;
    while (*position < end) {
        int digit = input_digit(input[*position]);
        if (digit < 0 || (unsigned int)digit >= base) {
            break;
        }
        if (parsed > (UINT64_MAX - (unsigned int)digit) / base) {
            *position = start;
            return 0;
        }
        parsed = parsed * base + (unsigned int)digit;
        (*position)++;
        digits++;
    }
    if (digits == 0) {
        *position = start;
        return 0;
    }
    *negative = sign < 0;
    *value = parsed;
    return 1;
}

static void assign_scanned_integer(
    va_list *arguments,
    format_length length,
    int signed_value,
    int negative,
    uint64_t value
) {
    if (signed_value) {
        int64_t result;
        if (negative) {
            result = value >= (uint64_t)INT64_MAX + 1
                ? INT64_MIN : -(int64_t)value;
        } else {
            result = (int64_t)value;
        }
        switch (length) {
            case FORMAT_LENGTH_HH: *va_arg(*arguments, signed char *) = (signed char)result; break;
            case FORMAT_LENGTH_H: *va_arg(*arguments, short *) = (short)result; break;
            case FORMAT_LENGTH_L: *va_arg(*arguments, long *) = (long)result; break;
            case FORMAT_LENGTH_LL: *va_arg(*arguments, long long *) = (long long)result; break;
            case FORMAT_LENGTH_Z: *va_arg(*arguments, ptrdiff_t *) = (ptrdiff_t)result; break;
            case FORMAT_LENGTH_T: *va_arg(*arguments, ptrdiff_t *) = (ptrdiff_t)result; break;
            case FORMAT_LENGTH_J: *va_arg(*arguments, intmax_t *) = (intmax_t)result; break;
            default: *va_arg(*arguments, int *) = (int)result; break;
        }
    } else {
        uint64_t result = negative ? (uint64_t)(0 - value) : value;
        switch (length) {
            case FORMAT_LENGTH_HH: *va_arg(*arguments, unsigned char *) = (unsigned char)result; break;
            case FORMAT_LENGTH_H: *va_arg(*arguments, unsigned short *) = (unsigned short)result; break;
            case FORMAT_LENGTH_L: *va_arg(*arguments, unsigned long *) = (unsigned long)result; break;
            case FORMAT_LENGTH_LL: *va_arg(*arguments, unsigned long long *) = (unsigned long long)result; break;
            case FORMAT_LENGTH_Z: *va_arg(*arguments, size_t *) = (size_t)result; break;
            case FORMAT_LENGTH_T: *va_arg(*arguments, size_t *) = (size_t)result; break;
            case FORMAT_LENGTH_J: *va_arg(*arguments, uintmax_t *) = (uintmax_t)result; break;
            default: *va_arg(*arguments, unsigned int *) = (unsigned int)result; break;
        }
    }
}

static void assign_scanned_count(va_list *arguments, format_length length, size_t count) {
    switch (length) {
        case FORMAT_LENGTH_HH: *va_arg(*arguments, signed char *) = (signed char)count; break;
        case FORMAT_LENGTH_H: *va_arg(*arguments, short *) = (short)count; break;
        case FORMAT_LENGTH_L: *va_arg(*arguments, long *) = (long)count; break;
        case FORMAT_LENGTH_LL: *va_arg(*arguments, long long *) = (long long)count; break;
        case FORMAT_LENGTH_Z: *va_arg(*arguments, size_t *) = count; break;
        case FORMAT_LENGTH_T: *va_arg(*arguments, ptrdiff_t *) = (ptrdiff_t)count; break;
        case FORMAT_LENGTH_J: *va_arg(*arguments, intmax_t *) = (intmax_t)count; break;
        default: *va_arg(*arguments, int *) = (int)count; break;
    }
}

int sscanf(const char *input, const char *format, ...) {
    va_list arguments;
    size_t input_position = 0;
    int assignments = 0;
    int conversions = 0;
    const char *cursor = format;

    if (input == NULL || format == NULL) {
        return EOF;
    }
    va_start(arguments, format);
    while (*cursor != '\0') {
        if (input_space(*cursor)) {
            while (input_space(*cursor)) {
                cursor++;
            }
            while (input_space(input[input_position])) {
                input_position++;
            }
            continue;
        }
        if (*cursor != '%') {
            if (input[input_position] != *cursor) {
                break;
            }
            cursor++;
            input_position++;
            continue;
        }
        cursor++;
        if (*cursor == '%') {
            if (input[input_position] != '%') {
                break;
            }
            cursor++;
            input_position++;
            continue;
        }

        int suppress = 0;
        if (*cursor == '*') {
            suppress = 1;
            cursor++;
        }
        int width = INT_MAX;
        if (*cursor >= '0' && *cursor <= '9') {
            if (!parse_number(&cursor, &width) || width == 0) {
                break;
            }
        }

        format_length length = FORMAT_LENGTH_DEFAULT;
        if (*cursor == 'h') {
            cursor++;
            length = *cursor == 'h' ? (cursor++, FORMAT_LENGTH_HH) : FORMAT_LENGTH_H;
        } else if (*cursor == 'l') {
            cursor++;
            length = *cursor == 'l' ? (cursor++, FORMAT_LENGTH_LL) : FORMAT_LENGTH_L;
        } else if (*cursor == 'z') {
            cursor++;
            length = FORMAT_LENGTH_Z;
        } else if (*cursor == 't') {
            cursor++;
            length = FORMAT_LENGTH_T;
        } else if (*cursor == 'j') {
            cursor++;
            length = FORMAT_LENGTH_J;
        }

        char conversion = *cursor;
        if (conversion == '\0') {
            break;
        }
        cursor++;
        conversions++;

        if (conversion == 'n') {
            if (!suppress) {
                assign_scanned_count(&arguments, length, input_position);
            }
            continue;
        }
        if (conversion == 'c') {
            size_t character_count = width == INT_MAX ? 1 : (size_t)width;
            size_t available = 0;
            while (available < character_count && input[input_position + available] != '\0') {
                available++;
            }
            if (available != character_count) {
                break;
            }
            if (!suppress) {
                char *destination = va_arg(arguments, char *);
                memcpy(destination, input + input_position, character_count);
                assignments++;
            }
            input_position += character_count;
            continue;
        }
        if (conversion == 's') {
            while (input_space(input[input_position])) {
                input_position++;
            }
            size_t start = input_position;
            while (input[input_position] != '\0' && !input_space(input[input_position])
                && input_position - start < (size_t)width) {
                input_position++;
            }
            if (input_position == start) {
                break;
            }
            if (!suppress) {
                char *destination = va_arg(arguments, char *);
                size_t length = input_position - start;
                memcpy(destination, input + start, length);
                destination[length] = '\0';
                assignments++;
            }
            continue;
        }

        int signed_value = conversion == 'd' || conversion == 'i';
        unsigned int base = conversion == 'o' ? 8
            : (conversion == 'x' || conversion == 'X') ? 16 : 10;
        int auto_base = conversion == 'i';
        if (!signed_value && conversion != 'u' && conversion != 'o'
            && conversion != 'x' && conversion != 'X') {
            break;
        }
        while (input_space(input[input_position])) {
            input_position++;
        }
        int negative = 0;
        uint64_t value = 0;
        if (!scan_integer(input, &input_position, width, base, auto_base, &negative, &value)) {
            break;
        }
        if (!suppress) {
            assign_scanned_integer(&arguments, length, signed_value, negative, value);
            assignments++;
        }
    }
    va_end(arguments);
    if (assignments == 0 && conversions == 0 && input[input_position] == '\0') {
        return EOF;
    }
    return assignments;
}
