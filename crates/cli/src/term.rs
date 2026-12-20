//! Whether a stream may carry color (SDS §9.5, IF-009).
//!
//! Color is the only control sequence rosamta writes, and only when the
//! stream is a terminal and `NO_COLOR` is not set. Standard output and
//! standard error are decided separately.

use std::io::IsTerminal;

/// The colors rosamta uses. When disabled every method returns the text
/// unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    enabled: bool,
}

const RESET: &str = "\x1b[0m";
const BOLD_RED: &str = "\x1b[1;31m";
const BOLD_YELLOW: &str = "\x1b[1;33m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";

impl Palette {
    /// No color.
    #[cfg(test)]
    pub(crate) const PLAIN: Self = Self { enabled: false };

    #[cfg(test)]
    pub(crate) const COLOR: Self = Self { enabled: true };

    /// For standard output.
    pub(crate) fn stdout() -> Self {
        Self::detect(std::io::stdout().is_terminal())
    }

    /// For standard error.
    pub(crate) fn stderr() -> Self {
        Self::detect(std::io::stderr().is_terminal())
    }

    fn detect(terminal: bool) -> Self {
        Self {
            enabled: terminal && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("{code}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn error(self, text: &str) -> String {
        self.paint(BOLD_RED, text)
    }

    pub(crate) fn warning(self, text: &str) -> String {
        self.paint(BOLD_YELLOW, text)
    }

    /// An added line of a diff, without its line ending.
    pub(crate) fn added(self, text: &str) -> String {
        self.paint(GREEN, text)
    }

    /// A removed line of a diff, without its line ending.
    pub(crate) fn removed(self, text: &str) -> String {
        self.paint(RED, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_palette_adds_no_control_characters() {
        let p = Palette::PLAIN;
        for text in [
            p.error("error"),
            p.warning("w"),
            p.added("+a"),
            p.removed("-a"),
        ] {
            assert!(!text.contains('\x1b'), "{text:?}");
        }
        assert_eq!(Palette::COLOR.error("error"), "\x1b[1;31merror\x1b[0m");
        assert_eq!(Palette::detect(false), Palette::PLAIN);
    }
}
