//! Translate crossterm key events into Arang's canonical key strings.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Canonical names used by `arang.key.bind`:
/// `a`, `C-s`, `A-x`, `Esc`, `Enter`, `BSpace`, `Tab`, `S-Tab`, `Del`,
/// `Space`, `Up`, `F1`, ...
pub fn key_to_string(event: &KeyEvent) -> Option<String> {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);

    let name = match event.code {
        KeyCode::Char(c) => {
            if c == ' ' {
                "Space".to_string()
            } else {
                let mut name = String::new();
                if ctrl {
                    name.push_str("C-");
                }
                if alt {
                    name.push_str("A-");
                }
                name.push(if ctrl { c.to_ascii_lowercase() } else { c });
                name
            }
        }
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Backspace => "BSpace".to_string(),
        KeyCode::Esc => "Esc".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::BackTab => "S-Tab".to_string(),
        KeyCode::Delete => "Del".to_string(),
        KeyCode::Insert => "Insert".to_string(),
        KeyCode::Home => "Home".to_string(),
        KeyCode::End => "End".to_string(),
        KeyCode::PageUp => "PageUp".to_string(),
        KeyCode::PageDown => "PageDown".to_string(),
        KeyCode::Up => "Up".to_string(),
        KeyCode::Down => "Down".to_string(),
        KeyCode::Left => "Left".to_string(),
        KeyCode::Right => "Right".to_string(),
        KeyCode::F(number) => format!("F{number}"),
        _ => return None,
    };

    if ctrl && !matches!(event.code, KeyCode::Char(_)) {
        return Some(format!("C-{name}"));
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEvent;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn names_common_keys() {
        assert_eq!(
            key_to_string(&key(KeyCode::Char('s'), KeyModifiers::CONTROL)).as_deref(),
            Some("C-s")
        );
        assert_eq!(
            key_to_string(&key(KeyCode::Char(' '), KeyModifiers::NONE)).as_deref(),
            Some("Space")
        );
        assert_eq!(
            key_to_string(&key(KeyCode::Backspace, KeyModifiers::NONE)).as_deref(),
            Some("BSpace")
        );
        assert_eq!(
            key_to_string(&key(KeyCode::BackTab, KeyModifiers::SHIFT)).as_deref(),
            Some("S-Tab")
        );
        assert_eq!(
            key_to_string(&key(KeyCode::Char('G'), KeyModifiers::SHIFT)).as_deref(),
            Some("G")
        );
    }
}
