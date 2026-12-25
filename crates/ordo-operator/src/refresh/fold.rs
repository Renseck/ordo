//! The folded view of the runs of one probe (spec 16.4, D146). Every line of every approval text is
//! in it and can be told apart, so the human reads all text that will run: a line that all runs
//! have stands once, one that differs stands once per run.

/// The approval text of one run, exactly as the approval view of that run alone prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Numbered {
    /// The run's number in the refresh, 1-based.
    pub n: usize,
    /// The text.
    pub text: String,
}

/// What stands before a line that all runs have in common.
const SHARED: &str = "=";

/// `line`, which ends in a newline, behind its mark. A mark has a fixed place, before the bar, so
/// a line that looks like one is still a line.
fn marked(mark: &str, line: &str) -> String {
    format!("{mark:>4}| {line}")
}

/// The texts of the runs of one probe, folded. Texts with a different number of lines are each
/// given in full: their lines cannot be laid side by side.
pub(crate) fn fold(runs: &[Numbered]) -> String {
    let texts: Vec<Vec<&str>> = runs
        .iter()
        .map(|r| r.text.split_inclusive('\n').collect())
        .collect();
    let Some(first) = texts.first() else {
        return String::new();
    };
    let mut out = String::new();
    if texts.iter().any(|t| t.len() != first.len()) {
        for (r, text) in runs.iter().zip(&texts) {
            let mark = r.n.to_string();
            out.extend(text.iter().map(|line| marked(&mark, line)));
        }
        return out;
    }
    for (i, line) in first.iter().enumerate() {
        if texts.iter().all(|t| t[i] == *line) {
            out.push_str(&marked(SHARED, line));
            continue;
        }
        for (r, text) in runs.iter().zip(&texts) {
            out.push_str(&marked(&r.n.to_string(), text[i]));
        }
    }
    out
}

/// The texts that `folded` holds for the runs with these numbers: what a reader makes of it.
#[cfg(test)]
pub(crate) fn unfold(folded: &str, numbers: &[usize]) -> Vec<Numbered> {
    let mut runs: Vec<Numbered> = numbers
        .iter()
        .map(|n| Numbered {
            n: *n,
            text: String::new(),
        })
        .collect();
    for line in folded.split_inclusive('\n') {
        let (mark, rest) = line.split_once("| ").unwrap_or_else(|| panic!("{line:?}"));
        let mark = mark.trim_start();
        let of = |r: &&mut Numbered| mark == SHARED || r.n.to_string() == mark;
        let mut hit = false;
        for r in runs.iter_mut().filter(of) {
            r.text.push_str(rest);
            hit = true;
        }
        assert!(hit, "{line:?} belongs to no run of {numbers:?}");
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(texts: &[&str]) -> Vec<Numbered> {
        let one = |(i, t): (usize, &&str)| Numbered {
            n: i + 9,
            text: (*t).to_owned(),
        };
        texts.iter().enumerate().map(one).collect()
    }

    #[test]
    fn a_folded_view_gives_every_text_back_byte_for_byte_d146() {
        let marker = "a\n   =| not shared\n  10| not of run 10\n=\n";
        for texts in [
            &["one\n\ntwo\n"][..],
            &["a\nb\n\nc\n", "a\nB\n\nc\n", "a\nb\n\nC\n"],
            &[marker, "a\n   =| not shared\n   9| another\n=\n"],
            &["\n\n\n", "\n \n\n"],
            &["a\nb\n", "a\n", "a\nb\nc\n"],
            &["a\r| b\n", "a\t| b\n"],
        ] {
            let runs = runs(texts);
            let numbers: Vec<usize> = runs.iter().map(|r| r.n).collect();
            let folded = fold(&runs);
            assert_eq!(unfold(&folded, &numbers), runs, "{folded}");
        }
        assert_eq!(fold(&[]), "");
    }

    #[test]
    fn a_line_in_common_stands_once_and_one_that_differs_once_per_run() {
        let folded = fold(&runs(&["a\nx\n", "a\ny\n"]));
        assert_eq!(folded, "   =| a\n   9| x\n  10| y\n");
    }
}
