//! The state tokens (spec 17.2): one glyph, colour and word per kind of state. The word is
//! always drawn next to the glyph; a colour is never the only signal.

use ordo_model::record::{RunState, StepOutcome};
use ratatui::style::Color;

/// A kind of state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    /// Something waits for the human.
    NeedsYou,
    /// A queued submission, or a run not started yet.
    Queued,
    /// A step runs.
    Running,
    /// The run whose step has the terminal.
    Foreground,
    /// A lock, a blackout or the lock order holds the run up.
    Blocked,
    /// A run succeeded, a step passed.
    Succeeded,
    /// A gate was waived with a note.
    Waived,
    /// A run, step or gate failed.
    Failed,
    /// The human cancelled it.
    Cancelled,
    /// Interrupted, or unknown on the target.
    Interrupted,
    /// Rejected, withdrawn or skipped.
    Rejected,
    /// An open obligation.
    Obligation,
    /// A hash mismatch, a leftover sensitive file, a recovery that deleted nothing.
    Integrity,
    /// Hidden from the agent until the release.
    Withheld,
}

impl Token {
    /// Every token.
    pub const ALL: [Token; 14] = [
        Token::NeedsYou,
        Token::Queued,
        Token::Running,
        Token::Foreground,
        Token::Blocked,
        Token::Succeeded,
        Token::Waived,
        Token::Failed,
        Token::Cancelled,
        Token::Interrupted,
        Token::Rejected,
        Token::Obligation,
        Token::Integrity,
        Token::Withheld,
    ];

    /// Its glyph, its ASCII form, its word and its colour, one of the 16 of every terminal.
    fn parts(self) -> (&'static str, &'static str, &'static str, Color) {
        match self {
            Token::NeedsYou => ("!", "!", "needs you", Color::Magenta),
            Token::Queued => ("○", "o", "queued", Color::Blue),
            Token::Running => ("►", ">", "running", Color::Cyan),
            Token::Foreground => ("▷", ">>", "foreground", Color::Cyan),
            Token::Blocked => ("‖", "||", "blocked", Color::Yellow),
            Token::Succeeded => ("✓", "v", "succeeded", Color::Green),
            Token::Waived => ("≈", "~", "waived", Color::Yellow),
            Token::Failed => ("✗", "x", "failed", Color::Red),
            Token::Cancelled => ("■", "#", "cancelled", Color::LightRed),
            Token::Interrupted => ("△", "^", "interrupted", Color::LightRed),
            Token::Rejected => ("–", "-", "rejected", Color::DarkGray),
            Token::Obligation => ("◆", "*", "obligation", Color::LightRed),
            Token::Integrity => ("▲", "^!", "integrity", Color::Red),
            Token::Withheld => ("⊘", "/", "withheld", Color::DarkGray),
        }
    }

    /// Its glyph.
    pub fn glyph(self, ascii: bool) -> &'static str {
        let (glyph, plain, ..) = self.parts();
        if ascii { plain } else { glyph }
    }

    /// Its word, where nothing says it more exactly.
    pub fn word(self) -> &'static str {
        self.parts().2
    }

    /// Its colour.
    pub fn colour(self) -> Color {
        self.parts().3
    }
}

/// A token with the word of the state it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The token.
    pub token: Token,
    /// The word: a state's own name when there is one.
    pub word: &'static str,
}

impl From<Token> for Mark {
    fn from(token: Token) -> Mark {
        Mark {
            token,
            word: token.word(),
        }
    }
}

impl From<RunState> for Mark {
    fn from(state: RunState) -> Mark {
        let token = match state {
            RunState::Queued | RunState::AwaitingStart | RunState::Waiting => Token::Queued,
            RunState::Blocked => Token::Blocked,
            RunState::Running => Token::Running,
            RunState::WaitingHuman => Token::NeedsYou,
            RunState::Succeeded => Token::Succeeded,
            RunState::Failed => Token::Failed,
            RunState::Cancelled => Token::Cancelled,
            RunState::Interrupted => Token::Interrupted,
            RunState::Rejected | RunState::Withdrawn => Token::Rejected,
        };
        Mark {
            token,
            word: state.as_str(),
        }
    }
}

impl From<StepOutcome> for Mark {
    fn from(outcome: StepOutcome) -> Mark {
        let token = match outcome {
            StepOutcome::Passed => Token::Succeeded,
            StepOutcome::Failed => Token::Failed,
            StepOutcome::Waived => Token::Waived,
            StepOutcome::Skipped => Token::Rejected,
            StepOutcome::Cancelled => Token::Cancelled,
            StepOutcome::Interrupted | StepOutcome::UnknownOnTarget => Token::Interrupted,
        };
        Mark {
            token,
            word: outcome.as_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_has_a_glyph_and_an_ascii_form_of_its_own() {
        for ascii in [false, true] {
            let mut all: Vec<_> = Token::ALL.iter().map(|t| t.glyph(ascii)).collect();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), Token::ALL.len(), "ascii: {ascii}");
        }
        assert!(Token::ALL.iter().all(|t| t.glyph(true).is_ascii()));
        assert!(
            Token::ALL
                .iter()
                .all(|t| t.glyph(false).chars().count() == 1)
        );
    }

    #[test]
    fn a_state_keeps_its_own_word() {
        let mark = Mark::from(StepOutcome::UnknownOnTarget);
        assert_eq!(
            (mark.token, mark.word),
            (Token::Interrupted, "unknown_on_target")
        );
        assert_eq!(Mark::from(RunState::WaitingHuman).word, "waiting_human");
    }
}
