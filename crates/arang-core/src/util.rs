//! Display-width helpers. The renderer and the cursor maths must agree, so
//! both use the functions here.

use unicode_width::UnicodeWidthChar;

/// Width of a character at display column `col`. Tabs advance to the next tab
/// stop; control characters are rendered as a single `·` cell.
pub fn char_width(ch: char, tab_width: usize, col: usize) -> usize {
    if ch == '\t' {
        let tw = tab_width.max(1);
        tw - (col % tw)
    } else if ch.is_control() {
        1
    } else {
        UnicodeWidthChar::width(ch).unwrap_or(0)
    }
}

/// The character that is actually painted for `ch` (tabs are expanded by the
/// caller, this only maps control characters).
pub fn paint_char(ch: char) -> char {
    if ch.is_control() && ch != '\t' {
        '·'
    } else {
        ch
    }
}

/// Display width of a whole string.
pub fn display_width(text: &str, tab_width: usize) -> usize {
    let mut col = 0;
    for ch in text.chars() {
        col += char_width(ch, tab_width, col);
    }
    col
}

/// Display column of the character boundary `char_col` inside `text`.
pub fn display_col(text: &str, char_col: usize, tab_width: usize) -> usize {
    let mut col = 0;
    for (index, ch) in text.chars().enumerate() {
        if index >= char_col {
            break;
        }
        col += char_width(ch, tab_width, col);
    }
    col
}

/// Number of characters needed to show a line number column of `total` lines.
pub fn number_width(total: usize) -> usize {
    total.max(1).to_string().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_advance_to_stops() {
        assert_eq!(display_width("\tx", 4), 5);
        assert_eq!(display_width("ab\tc", 4), 5);
        assert_eq!(display_col("ab\tc", 3, 4), 4);
    }

    #[test]
    fn wide_characters_count_twice() {
        assert_eq!(display_width("日本", 4), 4);
        assert_eq!(display_col("日x", 1, 4), 2);
    }
}
