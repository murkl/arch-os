//! Failed optional tasks of a finished run. Each row opens the failure like a stopped run's.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::script::Failure;
use crate::ui::detail::Act;
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Does, Flow, Key, Page};

pub struct ResultsPage {
    /// Title, the module's text for a chosen status, and the failure.
    failed: Vec<(String, Option<String>, Failure)>,
    list: List<usize>,
}

impl ResultsPage {
    pub fn new(failed: Vec<(String, Option<String>, Failure)>) -> ResultsPage {
        let list = List::new(
            failed
                .iter()
                .enumerate()
                .map(|(i, (title, ..))| Row::new(i, title.clone()))
                .collect(),
        );
        ResultsPage { failed, list }
    }
}

impl Page for ResultsPage {
    fn title(&self) -> String {
        t("Failed optional tasks")
    }

    fn id(&self, _: &Ctx) -> String {
        "results".into()
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        self.list.draw(area, buf, ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        vec![("↑↓", Does::Choose), ("⏎", Does::Open), ("esc", Does::Back)]
    }

    fn key(&mut self, key: Key, _: &mut Ctx) -> Flow {
        match self.list.key(key) {
            Picked::Open(i) => {
                let (_, said, f) = &self.failed[i];
                let acts = vec![Act::new(t("Back"), |_| Flow::Pop).does(Does::Back)];
                // Untitled: the task stands among the fields, as on the page of a failed run.
                Flow::Push(Box::new(super::result::ResultPage::new(
                    format!("result {i}"),
                    String::new(),
                    &said.clone().unwrap_or_else(|| t("Failed")),
                    Some(f),
                    acts,
                )))
            }
            Picked::Used => Flow::Stay,
            Picked::Ignored => Flow::Ignored,
        }
    }
}
