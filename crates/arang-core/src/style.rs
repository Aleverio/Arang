//! Style values shared by the kernel, the Lua API and the renderer.

/// A terminal colour, deliberately independent from any TUI crate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorSpec {
    #[default]
    Default,
    /// 0..=255 xterm palette index.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// A single style description. Unset attributes mean "inherit".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleSpec {
    pub fg: ColorSpec,
    pub bg: ColorSpec,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
    pub reversed: bool,
    pub strikethrough: bool,
}

impl StyleSpec {
    pub const fn new() -> Self {
        Self {
            fg: ColorSpec::Default,
            bg: ColorSpec::Default,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            reversed: false,
            strikethrough: false,
        }
    }

    pub fn is_plain(&self) -> bool {
        *self == StyleSpec::default()
    }

    /// Overlay `top` on top of `self`; only set fields of `top` win.
    pub fn overlay(self, top: StyleSpec) -> StyleSpec {
        StyleSpec {
            fg: if top.fg == ColorSpec::Default {
                self.fg
            } else {
                top.fg
            },
            bg: if top.bg == ColorSpec::Default {
                self.bg
            } else {
                top.bg
            },
            bold: self.bold || top.bold,
            italic: self.italic || top.italic,
            underline: self.underline || top.underline,
            dim: self.dim || top.dim,
            reversed: self.reversed || top.reversed,
            strikethrough: self.strikethrough || top.strikethrough,
        }
    }
}

/// Parse `#rrggbb`, `#rgb`, an xterm index or a colour name.
pub fn parse_color(raw: &str) -> Option<ColorSpec> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    if let Ok(index) = s.parse::<u16>() {
        if index <= 255 {
            return Some(ColorSpec::Indexed(index as u8));
        }
        return None;
    }
    let color = match s.to_ascii_lowercase().replace('_', "-").as_str() {
        "default" | "reset" | "none" => ColorSpec::Default,
        "black" => ColorSpec::Indexed(0),
        "red" | "dark-red" => ColorSpec::Indexed(1),
        "green" | "dark-green" => ColorSpec::Indexed(2),
        "yellow" | "dark-yellow" | "olive" => ColorSpec::Indexed(3),
        "blue" | "dark-blue" => ColorSpec::Indexed(4),
        "magenta" | "purple" | "dark-magenta" => ColorSpec::Indexed(5),
        "cyan" | "teal" | "dark-cyan" => ColorSpec::Indexed(6),
        "gray" | "grey" | "silver" | "white" => ColorSpec::Indexed(7),
        "darkgray" | "darkgrey" | "bright-black" => ColorSpec::Indexed(8),
        "lightred" | "bright-red" => ColorSpec::Indexed(9),
        "lightgreen" | "bright-green" | "lime" => ColorSpec::Indexed(10),
        "lightyellow" | "bright-yellow" => ColorSpec::Indexed(11),
        "lightblue" | "bright-blue" => ColorSpec::Indexed(12),
        "lightmagenta" | "bright-magenta" | "pink" => ColorSpec::Indexed(13),
        "lightcyan" | "bright-cyan" => ColorSpec::Indexed(14),
        "bright-white" => ColorSpec::Indexed(15),
        "orange" => ColorSpec::Indexed(208),
        _ => return None,
    };
    Some(color)
}

fn parse_hex(hex: &str) -> Option<ColorSpec> {
    let digits: Vec<u8> = hex
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<Vec<_>>>()?;
    match digits.len() {
        3 => Some(ColorSpec::Rgb(
            digits[0] * 17,
            digits[1] * 17,
            digits[2] * 17,
        )),
        6 => Some(ColorSpec::Rgb(
            digits[0] * 16 + digits[1],
            digits[2] * 16 + digits[3],
            digits[4] * 16 + digits[5],
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("#ff0000"), Some(ColorSpec::Rgb(255, 0, 0)));
        assert_eq!(parse_color("#f00"), Some(ColorSpec::Rgb(255, 0, 0)));
        assert_eq!(parse_color("123"), Some(ColorSpec::Indexed(123)));
        assert_eq!(parse_color("lightblue"), Some(ColorSpec::Indexed(12)));
        assert_eq!(parse_color("nope"), None);
    }
}
