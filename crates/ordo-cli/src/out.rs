//! Human-readable output (D110): every line for a human goes through
//! [`ordo_exec::visible::text`]; a value that must stay on one line is wrapped in
//! [`ordo_exec::visible::field`] where it is printed. JSON output and `log --raw` use
//! `println!` and `write_all`, so they stay byte for byte as they are.

/// `println!` for a human.
macro_rules! say {
    ($($t:tt)*) => { println!("{}", ordo_exec::visible::text(&format!($($t)*))) };
}

/// `print!` for a human.
macro_rules! put {
    ($($t:tt)*) => { print!("{}", ordo_exec::visible::text(&format!($($t)*))) };
}

/// `eprintln!` for a human.
macro_rules! note {
    ($($t:tt)*) => { eprintln!("{}", ordo_exec::visible::text(&format!($($t)*))) };
}

pub(crate) use {note, put, say};
