//! Dashboard: start row, answers under their headings, the way to more of them, actions and reset,
//! in declared order. The page behind it holds the settings it leaves out.
//! Every row opens a page, and the filter finds the rows of both.

use crate::spec::{Action, Entry, Setting};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::Then;
use super::message::MessagePage;
use crate::i18n::t;
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Does, Flow, Key, Page, Tone};

/// What a row opens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Start,
    Setting(&'static Setting),
    Language,
    More,
    Action(&'static Action),
    Reset,
}

pub struct DashboardPage {
    list: List<Item>,
    /// The page behind the dashboard.
    more: bool,
    /// The opening ran, on the first return to this page.
    opened: bool,
}

/// The group that lists the interface language first.
const LANGUAGE: &str = "Region";

/// Row of a setting and its answer.
fn answer(setting: &'static Setting, ctx: &Ctx) -> Row<Item> {
    Row::new(Item::Setting(setting), t(&setting.title))
        .detail(ctx.store.display(setting), Tone::Muted)
}

/// Visible answers under their group headings, the language first in its group, shown even with
/// the group hidden. Also returns the last group.
fn answers(ctx: &Ctx) -> (Vec<Row<Item>>, Option<&'static str>) {
    let language = || {
        Row::new(Item::Language, t("Interface language"))
            .detail(&crate::i18n::current().name, Tone::Muted)
    };
    let mut rows = Vec::new();
    let mut group = "";
    let mut placed = false;
    for setting in ctx.store.visible(false) {
        if *setting.group != *group {
            group = &setting.group;
            rows.push(Row::heading(t(group)));
            if group == LANGUAGE {
                rows.push(language());
                placed = true;
            }
        }
        rows.push(answer(setting, ctx));
    }
    if !placed {
        group = LANGUAGE;
        rows.push(Row::heading(t(LANGUAGE)));
        rows.push(language());
    }
    (rows, Some(group))
}

/// The settings the dashboard leaves out, under their headings.
fn further(ctx: &Ctx) -> Vec<Row<Item>> {
    let mut rows = Vec::new();
    for group in ctx
        .store
        .visible(true)
        .chunk_by(|a, b| *a.group == *b.group)
    {
        rows.push(Row::heading(t(&group[0].group)));
        rows.extend(group.iter().map(|s| answer(s, ctx)));
    }
    rows
}

impl DashboardPage {
    pub fn new() -> DashboardPage {
        DashboardPage {
            list: List::filterable(Vec::new()),
            more: false,
            opened: false,
        }
    }

    fn more() -> DashboardPage {
        DashboardPage {
            more: true,
            opened: true,
            ..DashboardPage::new()
        }
    }

    /// The rows of this page, then those of the other while the filter searches.
    fn rows(&self, ctx: &Ctx) -> Vec<Row<Item>> {
        let (mut rows, other) = match self.more {
            true => (further(ctx), self.entries(ctx)),
            false => (self.entries(ctx), further(ctx)),
        };
        if self.list.searching() {
            // Ends the last group, whose name the filter would match too.
            rows.push(Row::heading(""));
            rows.extend(other);
        }
        rows
    }

    /// Blank rows separate the start, the answers and each action group, except right before
    /// headed answers. Consecutive actions of a group share one heading, a blank row right under
    /// answers ending in that group.
    fn entries(&self, ctx: &Ctx) -> Vec<Row<Item>> {
        let mut rows = Vec::new();
        let mut gap = false;
        let mut under: Option<&str> = None;
        let mut ends: Option<&str> = None;
        for entry in &ctx.module.dashboard {
            let mut group = None;
            let (block, last) = match entry {
                Entry::Start => (vec![Row::new(Item::Start, t(&ctx.module.start))], None),
                Entry::Settings => answers(ctx),
                // It would open this page again.
                Entry::More if self.more => continue,
                Entry::More => (vec![Row::new(Item::More, t("More settings"))], None),
                Entry::Reset => (vec![Row::new(Item::Reset, t("Reset all answers"))], None),
                Entry::Action(name) => (
                    ctx.rows(std::slice::from_ref(name))
                        .into_iter()
                        .map(|a| {
                            group = a.group.as_deref();
                            Row::new(Item::Action(a), t(&a.title))
                        })
                        .collect(),
                    None,
                ),
            };
            if block.is_empty() {
                continue;
            }
            match group {
                Some(g) if ends == Some(g) => rows.push(Row::heading("")),
                Some(g) if under != Some(g) => rows.push(Row::heading(t(g))),
                Some(_) => {}
                None if gap && *entry != Entry::Settings => rows.push(Row::heading("")),
                None => {}
            }
            rows.extend(block);
            under = group;
            ends = last;
            gap = group.is_some() || matches!(entry, Entry::Start | Entry::Settings);
        }
        rows
    }
}

fn reset() -> Flow {
    let text = [
        t("Reset all answers?"),
        t("Deletes all answers and their file, then starts at the first question."),
    ];
    let go = |yes: bool, ctx: &mut Ctx| {
        if !yes {
            return Flow::Pop;
        }
        if let Err(e) = ctx.store.reset() {
            crate::error!("{}: {e}", ctx.store.path().display());
        }
        crate::info!("every answer reset");
        ctx.first = true;
        ctx.presets_seen = false;
        ctx.wizard = 0;
        super::next(ctx).in_place()
    };
    Flow::Push(Box::new(MessagePage::ask(&text.join("\n\n"), go)))
}

impl Page for DashboardPage {
    fn title(&self) -> String {
        match self.more {
            true => t("More settings"),
            false => String::new(),
        }
    }

    fn home(&self) -> bool {
        !self.more
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let rows = self.rows(ctx);
        self.list.set(rows);
        self.list.draw(area, buf, ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        if self.list.typing() {
            return vec![
                ("↑↓", Does::Choose),
                ("⏎", Does::Open),
                ("esc", Does::CloseFilter),
            ];
        }
        vec![
            ("↑↓", Does::Choose),
            ("⏎", Does::Open),
            ("f", Does::Filter),
            match self.more {
                true => ("esc", Does::Back),
                false => ("q", Does::Quit),
            },
        ]
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        let picked = self.list.key(key);
        // The key may have changed what the filter searches, and the next may come before a draw.
        let found = self.list.selected().and_then(|r| r.id);
        self.list.set(self.rows(ctx));
        // A row of the other page is gone once the search ends.
        if !self.list.searching()
            && self.list.selected().and_then(|r| r.id) != found
            && let Some(first) = self.list.rows().iter().find_map(|r| r.id)
        {
            self.list.focus(&first);
        }
        match picked {
            Picked::Open(Item::Start) => super::start(ctx),
            Picked::Open(Item::Setting(s)) => Flow::Push(Box::new(
                super::question::QuestionPage::setting(s, Then::Pop),
            )),
            Picked::Open(Item::Language) => {
                Flow::Push(Box::new(super::language::LanguagePage::new(Then::Pop)))
            }
            Picked::Open(Item::More) => Flow::Push(Box::new(DashboardPage::more())),
            Picked::Open(Item::Action(action)) => super::action::open(ctx, action),
            Picked::Open(Item::Reset) => reset(),
            Picked::Used => Flow::Stay,
            Picked::Ignored => Flow::Ignored,
        }
    }

    /// Rechecks requirements, since a card may have been plugged in. The first return runs the
    /// opening.
    fn resumed(&mut self, ctx: &mut Ctx) -> Flow {
        ctx.look();
        if !self.opened {
            self.opened = true;
            return super::next(ctx);
        }
        Flow::Stay
    }

    fn typing(&self) -> bool {
        self.list.typing()
    }
}
