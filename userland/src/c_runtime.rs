#[path = "c_runtime/ctype.rs"]
mod ctype;
#[path = "c_runtime/memory.rs"]
mod memory;
#[path = "c_runtime/stdlib.rs"]
mod stdlib;
#[path = "c_runtime/strings.rs"]
mod strings;

pub use ctype::{
    isalnum, isalpha, iscntrl, isdigit, isgraph, islower, isprint, ispunct, isspace, isupper,
    isxdigit, tolower, toupper,
};
pub use memory::{calloc, free, malloc, memchr, memcmp, memcpy, memmove, memset, realloc};
pub use stdlib::{abs, atoi, exit};
pub use strings::{
    strcasecmp, strcat, strchr, strcmp, strcpy, strdup, strlen, strncasecmp, strncat, strncmp,
    strncpy, strnlen, strrchr, strstr,
};
