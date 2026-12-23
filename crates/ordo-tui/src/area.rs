//! The parts of the console, by the names `docs/console.md` gives them, and the one list of
//! those that are not built yet (D126).

use crate::frame::Tab;

/// A part of the console with a place in `docs/console.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// The header.
    Header,
    /// The start sequence, at launch and after a project switch.
    StartUp,
    /// The command palette.
    Palette,
    /// The prompt line.
    PromptLine,
    /// What `ordo console` prints when it does not open.
    Refusal,
    /// Starting, running and closing the console on a terminal.
    Console,
    /// A tty step that has the terminal.
    Passthrough,
    /// The approval view of a take, a start or a recovery.
    Approval,
    /// The input form of a start.
    InputForm,
    /// The record view.
    Record,
    /// Going to another project without leaving.
    ProjectSwitch,
    /// A tab.
    Tab(Tab),
}

/// What is not built yet, with the task that builds it and takes it off this list.
pub const NOT_BUILT: [(Area, &str); 18] = [
    (Area::Header, "P2-T24"),
    (Area::StartUp, "P2-T24"),
    (Area::InputForm, "P2-T25"),
    (Area::Tab(Tab::Queue), "P2-T26"),
    (Area::Approval, "P2-T26"),
    (Area::Tab(Tab::NeedsYou), "P2-T27"),
    (Area::Tab(Tab::Runs), "P2-T28"),
    (Area::Record, "P2-T29"),
    (Area::Refusal, "P2-T30"),
    (Area::Console, "P2-T30"),
    (Area::Passthrough, "P2-T31"),
    (Area::Tab(Tab::Pipelines), "P2-T34"),
    (Area::Tab(Tab::Obligations), "P2-T35"),
    (Area::Tab(Tab::Project), "P2-T36"),
    (Area::Tab(Tab::Health), "P2-T37"),
    (Area::Tab(Tab::Tools), "P2-T38"),
    (Area::Tab(Tab::Settings), "P2-T39"),
    (Area::ProjectSwitch, "P2-T40"),
];

impl Area {
    /// Every part that is not a tab.
    const OTHERS: [Area; 11] = [
        Area::Header,
        Area::StartUp,
        Area::Palette,
        Area::PromptLine,
        Area::Refusal,
        Area::Console,
        Area::Passthrough,
        Area::Approval,
        Area::InputForm,
        Area::Record,
        Area::ProjectSwitch,
    ];

    /// Every part.
    pub fn all() -> impl Iterator<Item = Area> {
        let tabs = Tab::ALL.into_iter().map(Area::Tab);
        Area::OTHERS.into_iter().chain(tabs)
    }

    /// Its name, as `docs/console.md` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Area::Header => "header",
            Area::StartUp => "start-up screen",
            Area::Palette => "palette",
            Area::PromptLine => "prompt line",
            Area::Refusal => "start refusal",
            Area::Console => "the console itself",
            Area::Passthrough => "passthrough",
            Area::Approval => "approval view",
            Area::InputForm => "4 Pipelines · input form",
            Area::Record => "record view",
            Area::ProjectSwitch => "project switch",
            Area::Tab(tab) => tab.title(),
        }
    }

    /// The part that a place in `docs/console.md` starts with.
    pub fn of_place(place: &str) -> Option<Area> {
        let fits = |a: &Area| {
            let rest = place.strip_prefix(a.name());
            rest.is_some_and(|r| !r.starts_with(char::is_alphanumeric))
        };
        // `4 Pipelines · input form` starts with a tab's name too.
        Area::all().filter(fits).max_by_key(|a| a.name().len())
    }

    /// The task that builds it, when it is not built yet.
    pub fn not_built(self) -> Option<&'static str> {
        let mut all = NOT_BUILT.iter();
        all.find(|(a, _)| *a == self).map(|(_, task)| *task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_has_a_name_of_its_own_and_is_on_the_list_once() {
        for area in Area::all() {
            assert_eq!(Area::of_place(area.name()), Some(area));
            let on = NOT_BUILT.iter().filter(|(a, _)| *a == area).count();
            assert!(on <= 1, "{area:?}");
        }
        let place = "4 Pipelines · input form · Enter";
        assert_eq!(Area::of_place(place), Some(Area::InputForm));
        assert_eq!(Area::of_place("3 Runsx"), None);
    }

    #[test]
    fn the_not_built_list_names_the_tasks_that_are_to_come() {
        for (area, task) in NOT_BUILT {
            let n: Option<u32> = task.strip_prefix("P2-T").and_then(|n| n.parse().ok());
            assert!(
                n.is_some_and(|n| (24..=42).contains(&n)),
                "{area:?}: {task}"
            );
        }
        assert!(Area::Palette.not_built().is_none());
        assert!(Area::PromptLine.not_built().is_none());
    }
}
