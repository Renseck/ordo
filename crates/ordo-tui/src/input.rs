//! Which terminal events are input (spec 17.4, V37).

use ratatui::crossterm::event::{Event, KeyEvent, KeyEventKind};

/// Input the console acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A key was pressed.
    Key(KeyEvent),
    /// Text that came as one paste event. A terminal can also send a paste as single keys, so
    /// no rule may depend on the difference.
    Paste(String),
    /// The terminal has another size.
    Resize,
}

/// What `event` is to the console. The release of a key is none: the one that started the
/// console can be its first event. Nor is a change of the terminal's focus, or the mouse.
pub fn input(event: Event) -> Option<Input> {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => Some(Input::Key(key)),
        Event::Paste(text) => Some(Input::Paste(text)),
        Event::Resize(..) => Some(Input::Resize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    use super::*;

    #[test]
    fn only_a_press_is_a_key_v37() {
        let key = |kind| {
            Event::Key(KeyEvent::new_with_kind(
                KeyCode::Enter,
                KeyModifiers::NONE,
                kind,
            ))
        };
        assert!(matches!(
            input(key(KeyEventKind::Press)),
            Some(Input::Key(_))
        ));
        assert_eq!(input(key(KeyEventKind::Release)), None);
        assert_eq!(input(Event::FocusGained), None);
        assert_eq!(input(Event::FocusLost), None);
        assert_eq!(input(Event::Resize(100, 30)), Some(Input::Resize));
    }
}
