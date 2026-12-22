//! Human-readable output (D110): every line for a human goes through
//! [`ordo_exec::visible::text`] to the client's [`crate::human::Sink`]; a value that must stay
//! on one line is wrapped in [`ordo_exec::visible::field`] where it is printed.

/// A line on the client's output.
macro_rules! say {
    ($to:expr, $($t:tt)*) => {
        $to.out(&(ordo_exec::visible::text(&format!($($t)*)) + "\n"))
    };
}

/// Text on the client's output, as it is, without a line end of its own.
macro_rules! put {
    ($to:expr, $($t:tt)*) => { $to.out(&ordo_exec::visible::text(&format!($($t)*))) };
}

/// A line on the client's error output.
macro_rules! note {
    ($to:expr, $($t:tt)*) => {
        $to.err(&(ordo_exec::visible::text(&format!($($t)*)) + "\n"))
    };
}

pub(crate) use {note, put, say};
