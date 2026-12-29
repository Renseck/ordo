//! A step's stored streams (spec sections 9.2, 9.4 and 12.2): `out.raw`, `err.raw` and
//! `index.jsonl` under `steps/<n>/`, written after redaction. The unredacted stdout is kept in
//! memory for gate evaluation only.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ordo_model::record::{OutputSummary, Outputs};
use sha2::{Digest, Sha256};

use crate::hold::Hold;
use crate::redact::{LineBuffer, Rules};
use crate::terminal::SIZE;

/// Which stream a chunk came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// stdout.
    Out,
    /// stderr.
    Err,
    /// The merged PTY stream.
    Pty,
}

impl Stream {
    /// Its name in a warning.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Stream::Out => "stdout",
            Stream::Err => "stderr",
            Stream::Pty => "the terminal",
        }
    }

    fn tag(self) -> &'static str {
        match self {
            Stream::Out => "out",
            Stream::Err => "err",
            Stream::Pty => "pty",
        }
    }
}

struct Stored {
    file: File,
    buffer: LineBuffer,
    /// A pseudo-terminal's stream is held by its rows instead.
    hold: Option<Hold>,
    bytes: u64,
    lines: u64,
    hash: Sha256,
}

impl Stored {
    fn create(path: &Path) -> io::Result<Stored> {
        Ok(Stored {
            file: File::create(path)?,
            buffer: LineBuffer::default(),
            hold: None,
            bytes: 0,
            lines: 0,
            hash: Sha256::new(),
        })
    }

    fn summary(&self) -> OutputSummary {
        let digest = self.hash.clone().finalize();
        OutputSummary {
            bytes: self.bytes,
            lines: self.lines,
            sha256: digest.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }
}

/// The writer of one step's streams.
pub struct StepStreams {
    dir: PathBuf,
    /// `None` for a parser script: its stdout is held in memory only (spec 10.7).
    out: Option<Stored>,
    err: Stored,
    index: Option<File>,
    rules: Rules,
    stdout: Vec<u8>,
    /// Nothing is stored any more: the files are what their hashes say.
    finished: bool,
}

impl StepStreams {
    /// Creates `dir` (`steps/<n>`) with empty `out.raw`, `err.raw` and `index.jsonl`.
    pub fn create(dir: &Path, rules: Rules) -> io::Result<StepStreams> {
        std::fs::create_dir_all(dir)?;
        Ok(StepStreams {
            dir: dir.to_path_buf(),
            out: Some(Stored::create(&dir.join("out.raw"))?),
            err: Stored::create(&dir.join("err.raw"))?,
            index: Some(File::create(dir.join("index.jsonl"))?),
            rules,
            stdout: Vec::new(),
            finished: false,
        })
    }

    /// The streams of the `k`-th parser script of the step in `dir` (D45): stdout is held in
    /// memory only, never written; stderr goes, redacted, to `parser-<k>.err.raw`.
    pub fn parser(dir: &Path, k: u32, rules: Rules) -> io::Result<StepStreams> {
        StepStreams::stderr_only(dir, &format!("parser-{k}.err.raw"), rules)
    }

    /// Streams whose stdout is held in memory only and whose stderr goes, redacted, to
    /// `dir/<name>` (parser scripts, D45; choices commands, D36).
    pub fn stderr_only(dir: &Path, name: &str, rules: Rules) -> io::Result<StepStreams> {
        std::fs::create_dir_all(dir)?;
        Ok(StepStreams {
            dir: dir.to_path_buf(),
            out: None,
            err: Stored::create(&dir.join(name))?,
            index: None,
            rules,
            stdout: Vec::new(),
            finished: false,
        })
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Takes a chunk: kept in memory (stdout and pty), buffered per line, or held until its rows
    /// cannot change any more (pty), redacted, written. After
    /// [`StepStreams::finish`] it is an error, and nothing is kept.
    pub fn chunk(&mut self, stream: Stream, bytes: &[u8], at: &str) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::other("the step's streams are finished"));
        }
        if stream != Stream::Err {
            self.stdout.extend_from_slice(bytes);
        }
        let Some(target) = self.target(stream) else {
            return Ok(());
        };
        if stream == Stream::Pty {
            return self.hold(bytes, at);
        }
        let lines = target.buffer.push(bytes);
        for line in lines {
            self.store(stream, &line, at)?;
        }
        Ok(())
    }

    /// Flushes the partial last lines at end of stream; nothing is taken after it.
    pub fn finish(&mut self, at: &str) -> io::Result<()> {
        self.finished = true;
        let hold = self.out.as_mut().and_then(|out| out.hold.take());
        if let Some(mut hold) = hold {
            let rest = hold.finish(&mut self.rules);
            self.write(Stream::Pty, &rest, at)?;
        }
        for stream in [Stream::Out, Stream::Err] {
            let rest = self.target(stream).and_then(|t| t.buffer.finish());
            if let Some(rest) = rest {
                self.store(stream, &rest, at)?;
            }
        }
        if let Some(out) = &self.out {
            out.file.sync_all()?;
        }
        self.err.file.sync_all()?;
        match &self.index {
            Some(index) => index.sync_all(),
            None => Ok(()),
        }
    }

    fn target(&mut self, stream: Stream) -> Option<&mut Stored> {
        match stream {
            Stream::Out | Stream::Pty => self.out.as_mut(),
            Stream::Err => Some(&mut self.err),
        }
    }

    fn hold(&mut self, bytes: &[u8], at: &str) -> io::Result<()> {
        let Some(out) = self.out.as_mut() else {
            return Ok(());
        };
        let hold = out.hold.get_or_insert_with(|| Hold::new(SIZE));
        let ready = hold.push(bytes, &mut self.rules);
        self.write(Stream::Pty, &ready, at)
    }

    fn store(&mut self, stream: Stream, raw: &[u8], at: &str) -> io::Result<()> {
        let redacted = self.rules.line(raw);
        self.write(stream, &redacted, at)
    }

    /// Writes redacted bytes and their entry in the index.
    fn write(&mut self, stream: Stream, redacted: &[u8], at: &str) -> io::Result<()> {
        if redacted.is_empty() {
            return Ok(());
        }
        let target = match stream {
            Stream::Out | Stream::Pty => match self.out.as_mut() {
                Some(out) => out,
                None => return Ok(()),
            },
            Stream::Err => &mut self.err,
        };
        let offset = target.bytes;
        target.file.write_all(redacted)?;
        target.hash.update(redacted);
        target.bytes += redacted.len() as u64;
        target.lines += redacted.iter().filter(|b| **b == b'\n').count() as u64;
        let entry = serde_json::json!({
            "t": at,
            "stream": stream.tag(),
            "offset": offset,
            "len": redacted.len(),
        });
        let Some(index) = self.index.as_mut() else {
            return Ok(());
        };
        let mut line = entry.to_string().into_bytes();
        line.push(b'\n');
        index.write_all(&line)
    }

    /// The unredacted stdout (or pty stream), for gate evaluation; never written anywhere.
    pub fn stdout(&self) -> &[u8] {
        &self.stdout
    }

    /// The rules, for redacting gate values and infos with the same counts.
    pub fn rules_mut(&mut self) -> &mut Rules {
        &mut self.rules
    }

    /// The stored streams' summaries (an empty `out` for a parser script).
    pub fn outputs(&self) -> Outputs {
        Outputs {
            out: self.out.as_ref().map(Stored::summary).unwrap_or_default(),
            err: self.err.summary(),
        }
    }

    /// The rules, taken back (a parser script's redaction counts join its step's).
    pub fn into_rules(self) -> Rules {
        self.rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::Rule;

    #[test]
    fn stored_bytes_are_redacted_indexed_and_hashed_but_memory_keeps_stdout() {
        let dir = std::env::temp_dir().join(format!("ordo-streams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rules = Rules::new(vec![
            Rule::new("k", "KEY-[0-9]+").unwrap_or_else(|e| panic!("{e}")),
        ]);
        let mut s = StepStreams::create(&dir, rules).unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Out, b"a KEY-1\npart", "t1")
            .unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Err, b"oops\n", "t2")
            .unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Out, b"ial", "t3")
            .unwrap_or_else(|e| panic!("{e}"));
        s.finish("t4").unwrap_or_else(|e| panic!("{e}"));
        // D147: a chunk that comes too late changes nothing.
        assert!(s.chunk(Stream::Out, b"late\n", "t5").is_err());
        let out = std::fs::read(dir.join("out.raw")).unwrap_or_default();
        assert_eq!(out, b"a [REDACTED:k]\npartial");
        assert_eq!(s.stdout(), b"a KEY-1\npartial");
        let index = std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default();
        assert_eq!(index.lines().count(), 3);
        assert!(index.contains("\"offset\":15"));
        let o = s.outputs();
        assert_eq!((o.out.bytes, o.out.lines, o.err.lines), (22, 1, 1));
        assert_eq!(o.out.sha256.len(), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_terminal_s_rows_are_stored_when_they_cannot_change_any_more() {
        let dir = std::env::temp_dir().join(format!("ordo-tstreams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rules = Rules::new(vec![
            Rule::new("k", "^KEY-[0-9]+").unwrap_or_else(|e| panic!("{e}")),
        ]);
        let stored = || std::fs::read(dir.join("out.raw")).unwrap_or_default();
        let mut s = StepStreams::create(&dir, rules).unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Pty, b"a\x1b[3;1HKEY-1\r\n", "t1")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(stored(), b"");
        s.chunk(Stream::Pty, &b"\n".repeat(47), "t2")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(stored(), b"a\x1b[3;1H");
        s.finish("t3").unwrap_or_else(|e| panic!("{e}"));
        assert!(stored().starts_with(b"a\x1b[3;1H[REDACTED:k]\r\n"));
        let index = std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default();
        assert!(index.lines().all(|l| l.contains("\"pty\"")), "{index}");
        assert_eq!(index.lines().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_parser_script_keeps_stdout_in_memory_only_d45() {
        let dir = std::env::temp_dir().join(format!("ordo-pstreams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rules = Rules::new(vec![
            Rule::new("k", "KEY-[0-9]+").unwrap_or_else(|e| panic!("{e}")),
        ]);
        let mut s = StepStreams::parser(&dir, 2, rules).unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Out, b"{\"secret\": \"KEY-1\"}\n", "t1")
            .unwrap_or_else(|e| panic!("{e}"));
        s.chunk(Stream::Err, b"warn KEY-2\n", "t2")
            .unwrap_or_else(|e| panic!("{e}"));
        s.finish("t3").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.stdout(), b"{\"secret\": \"KEY-1\"}\n");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(names, ["parser-2.err.raw"]);
        let err = std::fs::read(dir.join("parser-2.err.raw")).unwrap_or_default();
        assert_eq!(err, b"warn [REDACTED:k]\n");
        assert_eq!(s.outputs().out.bytes, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
