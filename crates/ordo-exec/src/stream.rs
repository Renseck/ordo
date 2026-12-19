//! A step's stored streams (spec sections 9.2, 9.4 and 12.2): `out.raw`, `err.raw` and
//! `index.jsonl` under `steps/<n>/`, written after redaction. The unredacted stdout is kept in
//! memory for gate evaluation only.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ordo_model::record::{OutputSummary, Outputs};
use sha2::{Digest, Sha256};

use crate::redact::{LineBuffer, Rules};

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
    bytes: u64,
    lines: u64,
    hash: Sha256,
}

impl Stored {
    fn create(path: &Path) -> io::Result<Stored> {
        Ok(Stored {
            file: File::create(path)?,
            buffer: LineBuffer::default(),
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
    out: Stored,
    err: Stored,
    index: File,
    rules: Rules,
    stdout: Vec<u8>,
}

impl StepStreams {
    /// Creates `dir` (`steps/<n>`) with empty `out.raw`, `err.raw` and `index.jsonl`.
    pub fn create(dir: &Path, rules: Rules) -> io::Result<StepStreams> {
        std::fs::create_dir_all(dir)?;
        Ok(StepStreams {
            dir: dir.to_path_buf(),
            out: Stored::create(&dir.join("out.raw"))?,
            err: Stored::create(&dir.join("err.raw"))?,
            index: File::create(dir.join("index.jsonl"))?,
            rules,
            stdout: Vec::new(),
        })
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Takes a chunk: kept in memory (stdout and pty), buffered per line, redacted, written.
    pub fn chunk(&mut self, stream: Stream, bytes: &[u8], at: &str) -> io::Result<()> {
        if stream != Stream::Err {
            self.stdout.extend_from_slice(bytes);
        }
        let lines = self.target(stream).buffer.push(bytes);
        for line in lines {
            self.store(stream, &line, at)?;
        }
        Ok(())
    }

    /// Flushes the partial last lines at end of stream.
    pub fn finish(&mut self, at: &str) -> io::Result<()> {
        for stream in [Stream::Out, Stream::Err] {
            if let Some(rest) = self.target(stream).buffer.finish() {
                self.store(stream, &rest, at)?;
            }
        }
        self.out.file.sync_all()?;
        self.err.file.sync_all()?;
        self.index.sync_all()
    }

    fn target(&mut self, stream: Stream) -> &mut Stored {
        match stream {
            Stream::Out | Stream::Pty => &mut self.out,
            Stream::Err => &mut self.err,
        }
    }

    fn store(&mut self, stream: Stream, raw: &[u8], at: &str) -> io::Result<()> {
        let redacted = self.rules.line(raw);
        let target = match stream {
            Stream::Out | Stream::Pty => &mut self.out,
            Stream::Err => &mut self.err,
        };
        let offset = target.bytes;
        target.file.write_all(&redacted)?;
        target.hash.update(&redacted);
        target.bytes += redacted.len() as u64;
        target.lines += redacted.iter().filter(|b| **b == b'\n').count() as u64;
        let entry = serde_json::json!({
            "t": at,
            "stream": stream.tag(),
            "offset": offset,
            "len": redacted.len(),
        });
        let mut line = entry.to_string().into_bytes();
        line.push(b'\n');
        self.index.write_all(&line)
    }

    /// The unredacted stdout (or pty stream), for gate evaluation; never written anywhere.
    pub fn stdout(&self) -> &[u8] {
        &self.stdout
    }

    /// The rules, for redacting gate values and infos with the same counts.
    pub fn rules_mut(&mut self) -> &mut Rules {
        &mut self.rules
    }

    /// The stored streams' summaries.
    pub fn outputs(&self) -> Outputs {
        Outputs {
            out: self.out.summary(),
            err: self.err.summary(),
        }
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
}
