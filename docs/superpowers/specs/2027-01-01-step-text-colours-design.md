# Step text with colours and line numbers (P9)

Status: approved by Rens on 2027-01-01; built as P9. Section 12 lists where the code differs from this text, and it
wins. Amends the design spec `2026-12-19-ordo-design.md` in sections 11.1, 13.1,
17.1, 17.2 and 17.5; section 10 below lists the changes. New decisions are D207 to D211 (section 9).

## 1. Goal

The human reviews every script before it runs. Today the step text is one colour and has no line numbers, unlike the
editor the human reads code in. ordo shows the step text with colours per kind of token and with the script's line
numbers. The agent does nothing for it and cannot influence it: the dialect comes from the executor.

Not a goal:

- Reformatting. The text that is shown is the text that runs (hard rule 3), character for character. ordo never
  re-indents, re-wraps or reorders a script (D211).
- Other languages than the dialects ordo has: `bash`, `sh` and `pwsh` (`crates/ordo-model/src/project.rs:60`). A
  script in another language inside a heredoc stays plain.
- A lint or a refusal that comes from the lexer. Colours are a view. They are in no document, no hash, no record and
  no answer to an agent.
- Colours in the record view, in the log panes and in a document opened in full (`Esc: back to the document`). They
  can follow later; nothing here prevents it.

## 2. What the human sees

### 2.1 The approval view in the console

The document is as it is now. Where it holds a step text or a parser script text, those rows have:

- the colours of section 4;
- in the gutter, the line number of the script. Line 1 is the first line after the preamble's separator
  `# --- step script ---`, so the numbers are the ones that a lint names (`(script line 12)`). The rows of the preamble
  have no number. A parser script text has no preamble and counts from 1.

A row that continues a long line has the mark `+` in the gutter, as now, and no number.

```
   step text:
   ------------------------------------------------------------------------
   ORDO_RUN_ID='r-12'
   # --- step script ---
1  set -eu
2  for host in "$@"; do
3    ssh "$host" 'systemctl is-active app'   # one per host
 + || exit 3
4  done
   ------------------------------------------------------------------------
```

The gutter has one width for the whole document: the digits of the highest number, right-aligned, and then the two
columns that it has now (two spaces, or `+` and a space). A document without a script keeps the gutter of today.

### 2.2 The queue pane

"script as submitted" gets the same colours and numbers, counted from 1. The dialect is that of the executor that the
submission names, in the project as loaded. An executor that the project does not have gives plain text with numbers.

### 2.3 Line mode (`ordo approve`, `ordo start`)

The step text has the colours, under the condition that marks the hash digits today (D198): the terminal takes escape
sequences and `NO_COLOR` is not set. No line numbers: what line mode prints is the document's text, and a human copies
from it. Every line ends with a reset, so a colour never runs on into the next line or the prompt.

### 2.4 Without colours

`NO_COLOR`, `colour = "never"` and a terminal without escapes give exactly the characters of today, in line mode
byte for byte. The console keeps the line numbers: they are text, not colour.

There is no new key in `console.toml`. An older ordo refuses its console for as long as the file has a key that it
does not know (spec 17.6), and the key `colour` says enough.

## 3. Rules

These hold for every dialect and every client. Each has a test (section 8).

1. **No character changes.** The pieces that the lexer gives, joined, are exactly `visible::text` of the text (D110).
   Colour and number are added around characters, never instead of them.
2. **A region is structure.** Which rows are step text, and in which dialect, is said by the code that prints the
   document. Nothing finds a region by looking for `step text:` or a rule: a script can print those (as for D198).
3. **Unsure means plain.** Section 5 says for each dialect where the lexer gives up. From that place to the end of the
   text everything is plain. Plain means "read this"; it is never wrong.
4. **A comment is never dim.** A comment has a colour of its own and the same weight as code. What the lexer calls a
   comment by mistake still gets read.
5. **Text that may be code elsewhere is plain.** The body of a bash heredoc is plain: it is often a script for another
   interpreter.
6. **The same input gives the same colours.** The lexer is a pure function of dialect and text: no terminal, no
   environment, no clock, no file.
7. **Sixteen colours, and none that means something else.** No red (alarm), no dark gray (dim), and never bold with
   underline (the digits to type, D198).
8. **Once per text.** A text is lexed when it is shown first, not per drawing.

Spec 17.1 rule 4 says that colour is never the only signal. A token's kind has no glyph and no word. That is accepted
(D207): the signal is the text itself, which is complete without colour, and the kind of a token is no state of ordo.

## 4. Kinds and colours

The set is closed, like the set of parsers: a new kind is a change of code with a decision line.

| Kind | What | Colour |
|---|---|---|
| plain | everything else, and everything after a place where the lexer gave up | none |
| comment | from `#` to the end of the line; in pwsh also `<# ... #>` | green |
| string | a quoted string with its quotes; a pwsh here-string | yellow |
| variable | `$name`, `${...}`, `$(` and its `)`, `$((` and its `))`; in pwsh `$name`, `${name}`, `$(` and `)` | cyan |
| keyword | the reserved words of the dialect, where the dialect reads them as such | magenta |
| operator | pipes, lists, redirections, `;`, `&`; the heredoc operator with its delimiter word | light blue |

Numbers, command names and options are plain: a colour there tells a reviewer nothing that the text does not.

Inside a double-quoted string a variable and a substitution have the colour of a variable, and the code inside
`$( ... )` is lexed as code. The rest of the string is string.

## 5. The lexers

One module, `ordo_exec::syntax`, beside `ordo_exec::visible`. No dependency (D208). Two lexers: one for `sh` and
`bash`, one for `pwsh`. Each is a state machine over the characters of the raw text, with a stack for nesting.

The lexer reads the raw text, not the shown text. The shown text has a tab as spaces (D110), and bash ends a `<<-`
heredoc on a delimiter behind tabs only: a lexer of the shown text would not find that end.

### 5.1 sh and bash

Reads:

- `#` as a comment only at the start of a word, outside every quote, substitution body that is a string, and heredoc.
  So `$#`, `${#a}`, `a#b` and `${a#b}` are no comments.
- `'...'`, `"..."`, `$'...'`, `$"..."`, a backslash before any character, a backslash before a line end.
- `$name`, `$1`, `$?` and the other special parameters, `${...}` with nesting, `$(...)` with nesting, `$((...))`,
  and backquotes.
- Heredocs: `<<` and `<<-`, a delimiter with or without quotes, several on one line, the body from the next line to
  the line that is the delimiter (for `<<-` after its tabs). `<<<` is an operator and its word is lexed as a word.
- Reserved words at the place of a command: at the start of a line, and after `;`, `|`, `||`, `&&`, `&`, `(`, `{`,
  `then`, `do`, `else`, `elif`, `!` and `time`. The words: `if then else elif fi for while until do done case esac in
  function select time`, and `{ } ! [[ ]]`. `sh` has the same set without `function`, `select`, `[[` and `]]`.
- A carriage return is an ordinary character, as for the shell.

Gives up, and leaves the rest of the text plain:

- a quote, substitution, backquote or heredoc that has no end in the text: from its first character on;
- nesting deeper than 32: from the place where it would go deeper;
- a `case` inside `$(...)`: from the `case` on. Its patterns end in `)`, and only a parser knows that this `)` does
  not close the substitution.

The three places are the whole list. Anything else that the lexer does not know is a word, and a word is plain.

### 5.2 pwsh

Reads:

- `#` to the end of the line, and `<# ... #>` over lines. `#` inside a word (`a#b`) is no comment.
- `'...'` with `''` inside, `"..."` with a backtick before a character and `""` inside, here-strings `@'` and `@"` to
  a line that starts with `'@` or `"@`.
- `$name`, `$scope:name`, `${name}`, `$(...)` and `@(...)` with nesting, also inside a double-quoted string and a
  double-quoted here-string.
- The keywords of PowerShell 7 at the start of a statement, compared without case: `begin break catch class continue
  data do dynamicparam else elseif end enum exit filter finally for foreach function if in param process return switch
  throw trap try until using while`.
- `|`, `||`, `&&`, `;`, `&`, and the redirections (`>`, `>>`, `2>&1`, `*>`).
- CRLF and LF as a line end.

Gives up, and leaves the rest plain: a string, here-string or block comment without an end, and nesting deeper
than 32.

### 5.3 The interface

```rust
/// What a piece of a script is, for the human's eye only.
pub enum Kind { Plain, Comment, String, Variable, Keyword, Operator }

/// A piece of one line, as it is shown (D110).
pub struct Piece { pub kind: Kind, pub text: String }

/// The lines of `text` as pieces. Joined with a line end after each line, the pieces are
/// `visible::text(text)`.
pub fn lines(dialect: Dialect, text: &str) -> Vec<Vec<Piece>>;
```

A token over several lines (a string, a block comment) is one piece per line. `visible` gets one function that shows
a piece from a given column on, so that a tab inside a piece takes the same columns as in the whole line.

## 6. How a region reaches the client

```rust
/// A step text or a parser script text inside a document.
pub struct Script<'a> {
    pub dialect: Dialect,
    /// The raw text.
    pub text: &'a str,
    /// The index of the line that is script line 1.
    pub numbered_from: usize,
}

pub trait Sink {
    // ...
    /// Shows a script. A client may colour and number it; it changes no character (D210).
    fn script(&mut self, script: &Script);
}
```

`script` has no default. A default would let a sink that wraps another one (`Attended`,
`crates/ordo-operator/src/requests.rs:330`) drop the region without anybody noticing. Each of the sinks says what it
does; for most that is one line, `self.out(&visible::text(script.text))`, through one helper.

Three places print a script today with `put!` and call `script` instead: the step text of a block
(`crates/ordo-operator/src/approve.rs:917`), the step text of a pipeline's step and its parser script texts
(`crates/ordo-operator/src/pipeline.rs:1029`, `:1050`). `numbered_from` is the number of lines of the preamble; it is
known where the preamble and the script are joined. A parser script text has the dialect of the executor that runs it.

The clients:

- **Line mode** (`Term`, `crates/ordo-cli/src/term.rs:205`): `syntax::lines`, each piece in its colour, a reset at the
  end of each line. Without colours: as now.
- **The console** (`Routed`, `crates/ordo-operator/src/desk.rs:472`): the view of a flow becomes the text with its
  regions. A region is the byte range of the script in the view's text, `numbered_from`, and the pieces. `Routed`
  lexes once, when the script arrives. When the view is put away into the flow's messages, the regions are dropped:
  the messages are plain, as now.
- **The text pane** (`crates/ordo-tui/src/text.rs`): takes a text with regions. A line of a region is wrapped piece by
  piece, so a piece that goes on in the next row keeps its kind. The number of rows of a line is the one of today.
  The hash digits (D198) are marked in lines outside a region, as now.
- **The queue pane** builds its region itself (section 2.2), with the same type.

`Theme` gets `kind(Kind) -> Style`, which gives no colour when colours are off.

## 7. What does not change

The approval document and its sha256; the gates and prompts; records, journals and the state dir; every answer to an
agent; the schemas (`Kind` is in no stored type); the plugin (no command and no rule changes); `console.toml`.

## 8. Tests

| Rule | Test |
|---|---|
| 3.1 | Property test, both lexers, any text: the pieces joined are `visible::text`; no panic. `ordo-exec` has proptest already. |
| 3.1 | Line mode without a terminal: the tests of today stay green without a change. |
| 3.2 | A script that prints a rule, `step text:` and lines behind it: the region is the script and nothing else. A `context` with script text in it has no colour. |
| 3.3 | Per place of 5.1 and 5.2 where the lexer gives up: everything from there on is plain, and what was before keeps its kind. |
| 3.4, 3.7 | No kind has dark gray, red, or bold with underline. |
| 3.5 | A heredoc with Python that has `#` and one `'` in it: the body is plain, and the line after the delimiter is lexed as code. |
| 3.8 | A text of 5000 lines is lexed once over many drawings. |
| 5 | `<<-` with a delimiter behind tabs: the heredoc ends there. This is why the raw text is lexed. |
| 5.1 | A carriage return at the end of each line: nothing is a keyword by mistake, and the heredoc ends where bash ends it. |
| 2.1 | The numbers of a block with a preamble are those of its lints. A long line goes on with `+` and without a number. A wide character at the edge of a row. |
| 2.4 | With colours off, every cell has the colour of the terminal, and the characters are those with colours on. |

Two tests compare the lexer with the shell itself, over a corpus:

- **pwsh.** PowerShell's own tokenizer, `[System.Management.Automation.Language.Parser]::ParseInput`, gives the
  tokens of a script with their kind and their offsets. For every script of the corpus, the comments and strings of
  the lexer are the same ranges. `pwsh` is started with `-NoProfile` (known failure 8). Probed on 2027-01-01 with
  PowerShell 7.6.11: `Comment 0-4`, `StringExpandable 5-12` and `Comment 13-22` for a line comment, a string with `#`
  in it and a block comment.
- **bash.** `declare -f` prints a function without its comments and with the bodies of its heredocs. For every script
  of the corpus, wrapped in a function, the output of `declare -f` is the same with and without the pieces that the
  lexer calls a comment. Then what the lexer calls a comment is a comment for bash. Probed on 2027-01-01 with bash
  5.2.37 of Git for Windows: two comments were gone, `"a # not"`, `${#x} $#` and a heredoc body with `#` stayed. (I),
  V58: the same on the bash of CI on Linux. Until the test has run there, the comments of the corpus are also asserted
  by snapshots that Rens reads. A script of the dialect `sh` goes through bash for this test too.

The corpus is `tests/fixtures/syntax/<dialect>/`: 20 to 30 scripts from this project's own records, taken with
`ordo show <id> --json`, sanitised (hard rule 1), and the hand-written cases of 5.1 and 5.2. The strings of bash have
no such check; they are asserted by snapshots.

A hand trial by Rens before the push: an approval of a bash block and a pwsh block, in Windows Terminal and in the
old console window, with and without `NO_COLOR`.

## 9. Decisions

- **D207** Step texts have colours per kind of token and the script's line numbers, in the console; colours in line
  mode. A view only. The exception to spec 17.1 rule 4 with its reason (section 3). Rejected: numbers in line mode
  (what is printed is no longer the text); a key in `console.toml` (an older ordo refuses its console).
- **D208** The lexers are written by hand, and the set of kinds is closed. Rejected: `syntect` (a regex engine and
  grammar files, and grammars for far more than three dialects), `tree-sitter` (C code per grammar, a C compiler in
  the build), an external program such as `bat` (output that depends on what is installed, against rule 3.6).
- **D209** Unsure means plain; a comment is never dim; the body of a bash heredoc is plain. The reason: a wrong colour
  can make a reviewer skip code, and plain cannot.
- **D210** A script in a document is said by the code that prints it (`Sink::script`, without a default), never found
  in the text.
- **D211** ordo never reformats a script. Rejected: showing the output of `shfmt` or `Invoke-Formatter` (the human
  would approve a text that is not the text that runs; two external programs with versions of their own). Left open,
  as O35: a lint at the submission for a line with many commands or of great length.

## 10. Changes to the design spec and the documents

- 11.1: "step texts in full" gets "with colours and the script's line numbers (D207); neither is in the document".
- 13.1, `ordo approve` and `ordo start`: the colours, and their condition.
- 17.1 rule 4: the exception of D207.
- 17.2 and 17.5: the gutter of a document with a script.
- `docs/console.md`: the approval view and the queue pane. `docs/cli.md`: `approve` and `start`.
- `docs/roadmap.md`: the row P9, V58, O35.

## 11. Size

One pull request, nine tasks, each with its gate:

1. The decisions, the roadmap row, V58 and O35.
2. `visible`: a piece from a column on. `syntax`: the kinds, a lexer that gives plain only, the property test.
3. The lexer for sh and bash, its corpus, the probe for V58 and its test.
4. The lexer for pwsh, its corpus and the test against PowerShell's tokenizer.
5. `Sink::script`, the three places that call it, every sink; line mode with colours.
6. The view of a flow with its regions.
7. The text pane: pieces over rows, the gutter with numbers, `Theme::kind`.
8. The queue pane.
9. The documents of section 10 and the snapshots.

Task 3 is the one whose size is not certain: it depends on what the corpus holds.

## 12. As built

Where the code differs from the sections above, with the reason.

- **The names.** The type of 6 is `ScriptText`, with `ScriptText::step(dialect, text)`; `Script` was taken.
  `numbered_from` is counted by `preamble::lines_before_the_script`, which looks for the first separator, as the
  preamble's own reader does. A script that has the separator in it again moves no number.
- **A parser script text has a preamble** (2.1 said it has none): ordo renders it as it renders a step text, so its
  line 1 is the first line behind the separator too.
- **5.3.** The pieces are `visible::text(text)` when joined with a line end between the lines, not after each: a text
  that ends with a line end has an empty last line. The pieces are built character by character with the function
  that `visible::text` uses, so the rule holds by construction, and the property test proves it.
- **A region is whole lines.** A script that does not begin at the start of a line of the document, or does not end
  with a line end, is text and no region: a client has no rows that are the script's alone. The approval documents
  print every script on lines of its own.
- **Line mode** writes the colours only when the standard output is a terminal, besides the condition of D198. That is
  stricter than 2.3, and it is what makes the output of a pipe byte for byte that of before.
- **The queue pane** (2.2): a last line of the script without a line end is shown with one, as a line of the script.
- **bash.** `'` inside `"${x:-it's}"` opens a quote in bash and is a character in sh; bash itself said so when the
  first corpus was printed. `((` is arithmetic at the place of a command and behind `for`; a reserved word is one
  also behind `if`, `while` and `until`. Nesting deeper than 32 gives up at the opener that went too deep.
- **The test against bash** (8): a text of the dialect `sh` is printed with `bash --posix`. A comment inside
  backquotes is kept by `declare -f`, so the corpus has none; the lexer's own test has the case.
- **The corpus** (8) is `crates/ordo-exec/tests/syntax/<dialect>/`. The records of this project had five different
  scripts, all pwsh, not 20 to 30. The corpus is four of those, sanitised, the hand-written cases, and for the two
  comparisons with the shells also this repository's own scripts (`tools/`, `scripts/`, the hook, the kit's scripts,
  read only) and the preambles as ordo renders them. Each corpus file has its expected pieces beside it
  (`<name>.marked`), which are the snapshots that 8 asks for.
- **3.8** has no test that counts: the text pane takes pieces and has no lexer to call, and the queue pane writes its
  detail once per entry and state. The test is of a script of 5000 lines, drawn far into it.
- **The tasks.** A tenth task has the tests of 8 that no task had yet: a text that looks like a step text, and the long
  script.
