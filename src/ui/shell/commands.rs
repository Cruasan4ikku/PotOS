const MAX_ARGUMENTS: usize = 16;
const MAX_PATH_LENGTH: usize = os_kernel::fat16::MAX_PATH_LENGTH;

#[derive(Clone, Copy, Default)]
struct Range {
    start: u8,
    end: u8,
}

pub(super) struct ShellWords {
    bytes: [u8; super::COMMAND_CAPACITY],
    ranges: [Range; MAX_ARGUMENTS],
    count: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ParseError {
    TooManyArguments,
    UnclosedQuote,
    TrailingEscape,
}

impl ShellWords {
    pub(super) fn parse(input: &str) -> Result<Self, ParseError> {
        let mut words = Self {
            bytes: [0; super::COMMAND_CAPACITY],
            ranges: [Range::default(); MAX_ARGUMENTS],
            count: 0,
        };
        let mut length = 0;
        let mut token_start = 0;
        let mut token_active = false;
        let mut quote = None;
        let mut escaped = false;

        for byte in input.bytes() {
            if escaped {
                words.bytes[length] = byte;
                length += 1;
                escaped = false;
                token_active = true;
                continue;
            }

            if byte == b'\\' && quote != Some(b'\'') {
                if !token_active {
                    token_start = length;
                }
                escaped = true;
                token_active = true;
                continue;
            }

            if let Some(delimiter) = quote {
                if byte == delimiter {
                    quote = None;
                } else {
                    words.bytes[length] = byte;
                    length += 1;
                }
                token_active = true;
                continue;
            }

            match byte {
                b'\'' | b'"' => {
                    if !token_active {
                        token_start = length;
                    }
                    quote = Some(byte);
                    token_active = true;
                }
                byte if byte.is_ascii_whitespace() => {
                    if token_active {
                        words.push_range(token_start, length)?;
                        token_active = false;
                    }
                }
                _ => {
                    if !token_active {
                        token_start = length;
                    }
                    words.bytes[length] = byte;
                    length += 1;
                    token_active = true;
                }
            }
        }

        if escaped {
            return Err(ParseError::TrailingEscape);
        }
        if quote.is_some() {
            return Err(ParseError::UnclosedQuote);
        }
        if token_active {
            words.push_range(token_start, length)?;
        }
        Ok(words)
    }

    fn push_range(&mut self, start: usize, end: usize) -> Result<(), ParseError> {
        let range = self
            .ranges
            .get_mut(self.count)
            .ok_or(ParseError::TooManyArguments)?;
        range.start = u8::try_from(start).map_err(|_| ParseError::TooManyArguments)?;
        range.end = u8::try_from(end).map_err(|_| ParseError::TooManyArguments)?;
        self.count += 1;
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.count
    }

    pub(super) fn get(&self, index: usize) -> Option<&str> {
        if index >= self.count {
            return None;
        }
        let range = self.ranges.get(index)?;
        let bytes = &self.bytes[usize::from(range.start)..usize::from(range.end)];
        core::str::from_utf8(bytes).ok()
    }
}

pub(super) fn resolve_path<'a>(
    current_directory: &str,
    input: &str,
    output: &'a mut [u8; MAX_PATH_LENGTH + 1],
) -> Result<&'a str, ()> {
    let mut length = 0;
    if !input.starts_with('/') {
        append_path(
            &mut output[..MAX_PATH_LENGTH],
            &mut length,
            current_directory,
        )?;
    }

    for component in input.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if let Some(separator) = output[..length].iter().rposition(|byte| *byte == b'/') {
                    length = separator;
                } else {
                    length = 0;
                }
            }
            component => {
                if component.bytes().any(|byte| !byte.is_ascii_graphic()) {
                    return Err(());
                }
                if length != 0 {
                    append_byte(output, &mut length, b'/')?;
                }
                for byte in component.bytes() {
                    append_byte(output, &mut length, byte)?;
                }
            }
        }
    }

    output[length] = 0;
    core::str::from_utf8(&output[..length]).map_err(|_| ())
}

fn append_path(output: &mut [u8], length: &mut usize, path: &str) -> Result<(), ()> {
    for byte in path.bytes() {
        append_byte(output, length, byte)?;
    }
    Ok(())
}

fn append_byte(output: &mut [u8], length: &mut usize, byte: u8) -> Result<(), ()> {
    let slot = output.get_mut(*length).ok_or(())?;
    *slot = byte;
    *length += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ParseError, ShellWords, resolve_path};

    #[test]
    fn parses_quoted_and_escaped_arguments() {
        let words =
            ShellWords::parse(r#"run "bin/my app.elf" one 'two words' three\ four"#).unwrap();
        assert_eq!(words.len(), 5);
        assert_eq!(words.get(0), Some("run"));
        assert_eq!(words.get(1), Some("bin/my app.elf"));
        assert_eq!(words.get(2), Some("one"));
        assert_eq!(words.get(3), Some("two words"));
        assert_eq!(words.get(4), Some("three four"));
    }

    #[test]
    fn rejects_incomplete_shell_syntax() {
        assert_eq!(
            ShellWords::parse("run \"unfinished").err(),
            Some(ParseError::UnclosedQuote)
        );
        assert_eq!(
            ShellWords::parse("run trailing\\").err(),
            Some(ParseError::TrailingEscape)
        );
    }

    #[test]
    fn missing_optional_argument_is_none() {
        let words = ShellWords::parse("run").unwrap();
        assert_eq!(words.get(1), None);
    }

    #[test]
    fn resolves_relative_and_parent_paths_without_escaping_root() {
        let mut output = [0; 65];
        assert_eq!(
            resolve_path("APPS/TOOLS", "../README.TXT", &mut output),
            Ok("APPS/README.TXT")
        );
        assert_eq!(resolve_path("", "../../../", &mut output), Ok(""));
        assert_eq!(
            resolve_path("APPS", "/BIN/HELLO.ELF", &mut output),
            Ok("BIN/HELLO.ELF")
        );
    }

    #[test]
    fn rejects_paths_longer_than_fat16_limit() {
        let mut output = [0; 65];
        let long_path = "A".repeat(65);
        assert!(resolve_path("", &long_path, &mut output).is_err());
    }
}
