//! The frame around every tab (spec 17.2): header, tabs, body, prompt line and footer.

use ordo_exec::visible::field;
use ordo_operator::prompt::Prompt;
use ordo_operator::supervisor::Asked;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::fit;
use crate::keys::Hint;
use crate::pane::{below, row, rule};
use crate::prompt::PromptLine;
use crate::theme::Theme;
use crate::token::Token;

/// The smallest screen the console draws on (D109).
pub const MIN: (u16, u16) = (100, 30);

/// The tabs, one operator job each (spec 17.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tab {
    /// Everything that waits for the human.
    NeedsYou,
    /// Submissions.
    Queue,
    /// Runs and their records.
    Runs,
    /// Pipelines and their start.
    Pipelines,
    /// Open and dismissed obligations.
    Obligations,
    /// Executors, policy, locks, windows.
    Project,
    /// What doctor reports, leftovers, retention.
    Health,
    /// Validation, schemas, help.
    Tools,
    /// The project and the view defaults.
    Settings,
}

impl Tab {
    /// Every tab in order.
    pub const ALL: [Tab; 9] = [
        Tab::NeedsYou,
        Tab::Queue,
        Tab::Runs,
        Tab::Pipelines,
        Tab::Obligations,
        Tab::Project,
        Tab::Health,
        Tab::Tools,
        Tab::Settings,
    ];

    /// Its name, with the key that opens it.
    pub fn title(self) -> &'static str {
        match self {
            Tab::NeedsYou => "1 Needs you",
            Tab::Queue => "2 Queue",
            Tab::Runs => "3 Runs",
            Tab::Pipelines => "4 Pipelines",
            Tab::Obligations => "5 Obligations",
            Tab::Project => "6 Project",
            Tab::Health => "7 Health",
            Tab::Tools => "8 Tools",
            Tab::Settings => "9 Settings",
        }
    }

    /// The tab that `key` opens.
    pub fn of_key(key: char) -> Option<Tab> {
        let mut all = Tab::ALL.into_iter();
        all.find(|t| t.title().starts_with(key))
    }
}

/// What the header tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The project's id.
    pub project: String,
    /// Its definitions tree.
    pub path: String,
    /// `ref <ref>@<short commit>`, or `worktree`.
    pub definitions: String,
    /// The definitions could not be read again: what is shown is the copy read before (D129).
    pub stale: bool,
    /// Whether the state dir can be written.
    pub writable: bool,
    /// The value of `ORDO_STATE_DIR` when it is set.
    pub state_override: Option<String>,
    /// How much there is of a kind; what there is none of is not shown.
    pub counts: Vec<(Token, usize)>,
}

/// The words of a counter. The token's own, but for the first and the last.
fn counted(token: Token, n: usize) -> &'static str {
    match (token, n) {
        (Token::NeedsYou, 1) => "needs you",
        (Token::NeedsYou, _) => "need you",
        (Token::Obligation, 2..) => "obligations",
        (Token::Integrity, _) => "health",
        _ => token.word(),
    }
}

impl Header {
    fn count(&self, token: Token) -> usize {
        let of = self.counts.iter().filter(|(t, _)| *t == token);
        of.map(|(_, n)| n).sum()
    }

    fn line(&self, path: bool, words: bool, theme: Theme) -> Line<'static> {
        let bar = || Span::styled(format!(" {} ", theme.bar()), theme.dim());
        let mut line = Line::from(vec![Span::styled("ordo", theme.strong()), bar()]);
        line.push_span(Span::raw(field(&self.project)));
        if path {
            let path = format!(" {} {}", field(&self.path), theme.dot());
            line.push_span(Span::styled(path, theme.dim()));
        }
        let definitions = format!(" {}", field(&self.definitions));
        let style = if self.stale {
            theme.alarm()
        } else {
            theme.dim()
        };
        line.push_span(Span::styled(definitions, style));
        line.push_span(bar());
        line.push_span(if self.writable {
            Span::styled("state RW", theme.token(Token::Succeeded))
        } else {
            Span::styled("state RO", theme.alarm())
        });
        if let Some(dir) = &self.state_override {
            let dir = format!(" ORDO_STATE_DIR {}", field(dir));
            line.push_span(Span::styled(dir, theme.alarm()));
        }
        line.push_span(bar());
        let some = self.counts.iter().filter(|(_, n)| *n > 0);
        let counts: Vec<_> = some
            .map(|(t, n)| {
                let mut text = format!("{} {n}", theme.glyph(*t));
                if words {
                    text = format!("{text} {}", counted(*t, *n));
                }
                Span::styled(text, theme.token(*t))
            })
            .collect();
        if counts.is_empty() {
            line.push_span(Span::styled("nothing needs you", theme.dim()));
        }
        for (n, count) in counts.into_iter().enumerate() {
            if n > 0 {
                line.push_span(Span::raw("  "));
            }
            line.push_span(count);
        }
        line
    }

    /// The header in `width` columns: the path goes first, then the counters' words. What is
    /// too long even then is the names; they are cut, the counters are not.
    fn fitted(&self, width: u16, theme: Theme) -> Line<'static> {
        let width = usize::from(width);
        for (path, words) in [(true, true), (false, true), (false, false)] {
            let line = self.line(path, words, theme);
            if line.width() <= width {
                return line;
            }
        }
        let mut line = self.line(false, false, theme);
        for columns in [24, 16, 12, 8] {
            let cut = |name: &str| fit::cut(&field(name), columns, theme.cut());
            let short = Header {
                project: cut(&self.project),
                definitions: cut(&self.definitions),
                state_override: self.state_override.as_deref().map(cut),
                ..self.clone()
            };
            line = short.line(false, false, theme);
            if line.width() <= width {
                break;
            }
        }
        line
    }
}

/// The footer's lines: as many as every key needs.
fn footer(keys: &[Hint], width: u16, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = vec![Line::default()];
    for hint in keys {
        let used = lines.last().map_or(0, Line::width);
        let keys = theme.keys(hint.keys);
        let need = fit::width(&keys) + 1 + fit::width(hint.does);
        if used > 0 && used + 2 + need > usize::from(width) {
            lines.push(Line::default());
        }
        let Some(line) = lines.last_mut() else {
            continue;
        };
        if line.width() > 0 {
            line.push_span(Span::raw("  "));
        }
        line.push_span(Span::styled(keys, theme.strong()));
        line.push_span(Span::raw(format!(" {}", hint.does)));
    }
    lines
}

/// What the frame around a tab shows.
pub struct Chrome<'a> {
    /// The header.
    pub header: &'a Header,
    /// The open tab; `None` on the start-up screen, which has none.
    pub tab: Option<Tab>,
    /// The footer: every key of the pane that has the focus, then the global ones
    /// ([`crate::keys::footer`]).
    pub keys: &'a [Hint],
    /// What the console says about the last thing that was done, a line each.
    pub says: &'a [String],
    /// The active question.
    pub asked: Option<&'a Asked>,
    /// What was typed for it; `None` when keys do not go to the prompt line.
    pub typed: Option<&'a Prompt>,
    /// A line of the console's own that is typed now, with its label: it has the keys.
    pub line: Option<(&'a str, &'a str)>,
}

impl Chrome<'_> {
    /// Draws the frame; the area of the tab's panes, or `None` when the screen is too small
    /// for any of it. Then the caller drops keys and clears the prompt (D109).
    pub fn draw(&self, f: &mut Frame, theme: Theme) -> Option<Rect> {
        let area = f.area();
        if area.width < MIN.0 || area.height < MIN.1 {
            self.too_small(f, theme);
            return None;
        }
        f.render_widget(self.header.fitted(area.width, theme), row(area, 0));
        rule(f, below(area, 1), theme);
        let top = if self.tab.is_some() {
            f.render_widget(self.tabs(theme), row(area, 2));
            rule(f, below(area, 3), theme);
            4
        } else {
            2
        };

        let foot = footer(self.keys, area.width, theme);
        let foot_height = u16::try_from(foot.len()).unwrap_or(u16::MAX);
        let prompt = match self.line {
            Some((label, text)) => PromptLine::line(label, text, area.width, theme),
            None => PromptLine::new(self.asked, self.typed, area.width, theme),
        };
        let columns = usize::from(area.width).max(1);
        let says = self.says.iter().flat_map(|l| fit::rows(&field(l), columns));
        let says: Vec<String> = says.collect();
        let says_height = u16::try_from(says.len()).unwrap_or(u16::MAX);
        let bottom = prompt.height().saturating_add(foot_height) + 1;
        let body = below(area, top);
        // The question and the keys come first.
        let says_height = says_height.min(body.height.saturating_sub(bottom) / 2);
        let height = body.height.saturating_sub(bottom + says_height);
        let end = below(body, height);
        for (n, text) in (0..says_height).zip(says) {
            f.render_widget(Line::styled(text, theme.strong()), row(end, n));
        }
        let end = below(end, says_height);
        rule(f, end, theme);
        let end = below(end, 1);
        prompt.draw(f, end, theme);
        let end = below(end, prompt.height());
        for (n, line) in (0..end.height).zip(foot) {
            f.render_widget(line, row(end, n));
        }
        Some(Rect { height, ..body })
    }

    fn tabs(&self, theme: Theme) -> Line<'static> {
        let tab = |t: Tab| {
            let open = Some(t) == self.tab;
            let style = if open {
                theme.chosen()
            } else {
                Default::default()
            };
            // Without colours and styles the open tab still shows.
            let text = if open {
                format!("[{}]", t.title())
            } else {
                format!(" {} ", t.title())
            };
            Span::styled(text, style)
        };
        Tab::ALL.into_iter().map(tab).collect()
    }

    fn too_small(&self, f: &mut Frame, theme: Theme) {
        let area = f.area();
        let x = theme.times();
        let (runs, human) = (
            self.header.count(Token::Running) + self.header.count(Token::Blocked),
            self.header.count(Token::NeedsYou),
        );
        let lines = [
            format!(
                "terminal too small: {}{x}{}, needs {}{x}{}",
                area.width, area.height, MIN.0, MIN.1
            ),
            format!("{runs} running or blocked, {human} waiting for you"),
        ];
        let columns = usize::from(area.width).max(1);
        let rows = lines.iter().flat_map(|l| fit::rows(l, columns));
        for (n, text) in (0..area.height).zip(rows) {
            f.render_widget(Line::raw(text), row(area, n));
        }
    }
}

#[cfg(test)]
mod tests {
    use ordo_operator::human::{Kind, Question, Subject};
    use ordo_operator::supervisor::About;
    use ratatui::style::Color;

    use super::*;
    use crate::area::Area;
    use crate::keys::{footer as footer_of, pane_of};
    use crate::pane::{beside, pane};
    use crate::testing::{cells, draw, plain};

    fn header() -> Header {
        Header {
            project: "example".into(),
            path: "/work/example".into(),
            definitions: "ref main@0123456".into(),
            stale: false,
            writable: true,
            state_override: None,
            counts: vec![
                (Token::NeedsYou, 3),
                (Token::Running, 2),
                (Token::Blocked, 1),
                (Token::Obligation, 1),
                (Token::Integrity, 0),
            ],
        }
    }

    fn keys() -> Vec<Hint> {
        let queue = pane_of(Area::Tab(Tab::Queue), "");
        queue.map(footer_of).unwrap_or_default()
    }

    fn screen(f: &mut Frame, header: &Header, keys: &[Hint], theme: Theme) {
        let asked = Asked {
            flow: 1,
            question: Question {
                id: 1,
                kind: Kind::YesNo,
                subject: Subject::run("r-1"),
                prompt: "cancel the run r-1? [y/N] ".into(),
            },
            about: About::Flow,
            hints: Vec::new(),
            active: true,
        };
        let chrome = Chrome {
            header,
            tab: Some(Tab::Queue),
            keys,
            says: &[],
            asked: Some(&asked),
            typed: Some(&Prompt::default()),
            line: None,
        };
        let Some(body) = chrome.draw(f, theme) else {
            return;
        };
        let (left, right) = beside(f, body, 40, theme);
        pane(f, left, "Queue", true, theme);
        pane(f, right, "Submission", false, theme);
    }

    #[test]
    fn the_frame_at_its_design_size_and_at_its_smallest() {
        insta::assert_snapshot!(
            "frame_140x40",
            draw(140, 40, |f| screen(f, &header(), &keys(), plain()))
        );
        let ascii = Theme::new(false, true);
        insta::assert_snapshot!(
            "frame_100x30_ascii",
            draw(100, 30, |f| screen(f, &header(), &keys(), ascii))
        );
    }

    #[test]
    fn a_screen_that_is_too_small_says_so_and_what_goes_on_d109() {
        for (w, h) in [(99, 30), (100, 29), (20, 5), (1, 1)] {
            let seen = draw(w, h, |f| screen(f, &header(), &keys(), plain()));
            assert!(!seen.contains("Queue"), "{seen}");
        }
        insta::assert_snapshot!(draw(50, 4, |f| screen(f, &header(), &keys(), plain())));
    }

    #[test]
    fn the_header_loses_the_path_then_the_words_and_never_a_counter() {
        let mut long = header();
        long.path = "/a/path".repeat(10);
        let text = |h: &Header, width: u16| h.fitted(width, plain()).to_string();
        assert!(text(&header(), 140).contains("/work/example"));
        let short = text(&long, 100);
        assert!(!short.contains("/a/path") && short.contains("! 3 need you"));
        long.state_override = Some("/tmp/a/state/dir/of/a/test".into());
        long.project = "a-project-with-a-long-name".into();
        long.definitions = "ref a-branch-with-a-long-name@0123456".into();
        long.counts.push((Token::Integrity, 12));
        let short = text(&long, 100);
        assert!(short.contains("ORDO_STATE_DIR /tmp/"), "{short}");
        for count in ["! 3", "► 2", "‖ 1", "◆ 1", "▲ 12"] {
            assert!(short.contains(count), "{short}");
        }
        assert!(fit::width(&short) <= 100, "{short}");
        assert!(text(&Header::default(), 100).contains("state RO"));
    }

    #[test]
    fn the_footer_has_every_key_however_many_there_are() {
        let many = [Hint {
            keys: "x",
            does: "one of many keys",
        }; 14];
        let lines = footer(&many, 100, plain());
        assert!(lines.iter().all(|l| l.width() <= 100));
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        assert_eq!(text.matches("one of many keys").count(), 14);
        let seen = draw(100, 30, |f| screen(f, &header(), &many, plain()));
        assert!(seen.matches("one of many").count() == 14 && seen.contains("cancel the run r-1?"));
    }

    #[test]
    fn colours_are_of_the_sixteen_and_none_without_them() {
        let colours = |theme: Theme| {
            let buffer = cells(140, 40, |f| {
                screen(f, &header(), &keys(), theme);
                for (n, t) in (5..).zip(Token::ALL) {
                    f.render_widget(theme.mark(t.into()), row(f.area(), n));
                }
            });
            let of = buffer.content.iter().flat_map(|c| [c.fg, c.bg]);
            of.filter(|c| *c != Color::Reset).collect::<Vec<_>>()
        };
        assert_eq!(colours(plain()), []);
        let used = colours(Theme::new(true, false));
        assert!(used.len() > 20);
        let extended = |c: &Color| matches!(c, Color::Rgb(..) | Color::Indexed(_));
        assert!(!used.iter().any(extended));
    }

    #[test]
    fn a_digit_opens_its_tab() {
        for (n, tab) in ('1'..='9').zip(Tab::ALL) {
            assert_eq!(Tab::of_key(n), Some(tab));
        }
        assert_eq!(Tab::of_key('N'), None);
        assert_eq!(Tab::of_key('0'), None);
    }
}
