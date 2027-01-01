//! The settings the dashboard leaves out, under their headings.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::Then;
use super::dashboard::answer;
use super::question::QuestionPage;
use crate::i18n::t;
use crate::spec::Setting;
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Does, Flow, Key, Page};

pub struct MorePage {
    list: List<&'static Setting>,
}

impl MorePage {
    pub fn new() -> MorePage {
        MorePage {
            list: List::filterable(Vec::new()),
        }
    }
}

fn rows(ctx: &Ctx) -> Vec<Row<&'static Setting>> {
    let mut rows = Vec::new();
    for group in ctx
        .store
        .visible(true)
        .chunk_by(|a, b| *a.group == *b.group)
    {
        rows.push(Row::heading(t(&group[0].group)));
        rows.extend(group.iter().map(|s| answer(*s, s, ctx)));
    }
    rows
}

impl Page for MorePage {
    fn title(&self) -> String {
        t("More settings")
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        self.list.set(rows(ctx));
        self.list.draw(area, buf, ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        let mut hints = vec![("↑↓", Does::Choose), ("⏎", Does::Open)];
        hints.extend(match self.list.typing() {
            true => vec![("esc", Does::CloseFilter)],
            false => vec![("f", Does::Filter), ("esc", Does::Back)],
        });
        hints
    }

    fn key(&mut self, key: Key, _: &mut Ctx) -> Flow {
        match self.list.key(key) {
            Picked::Open(s) => Flow::Push(Box::new(QuestionPage::setting(s, Then::Pop))),
            Picked::Used => Flow::Stay,
            Picked::Ignored => Flow::Ignored,
        }
    }

    fn typing(&self) -> bool {
        self.list.typing()
    }
}
