//! Result of an action or a task, built like the page a finished run ends on: the outcome in the
//! module's words or the runtime's, where it failed, what the tool said, then the log and the
//! way on.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::tf;
use crate::script::Failure;
use crate::ui::detail::{Act, Block, Detail, outcome};
use crate::ui::{Ctx, Does, Flow, Key, Nav, Page};

pub struct ResultPage {
    id: String,
    title: String,
    failed: bool,
    detail: Detail,
}

impl ResultPage {
    /// The last of `acts` leaves the page. The page opens on it, the log stands above it.
    pub fn new(
        id: String,
        title: String,
        words: &str,
        failure: Option<&Failure>,
        mut acts: Vec<Act>,
    ) -> ResultPage {
        let mut body = outcome(words, failure, Vec::new());
        // The path names the action already.
        body.retain(|b| !matches!(b, Block::Field(_, value, _) if *value == title));
        if let Some(log) = super::log::row(failure) {
            acts.insert(acts.len().saturating_sub(1), log);
        }
        let last = acts.len().saturating_sub(1);
        let mut detail = Detail::default();
        detail.stopped = Some(failure.is_some());
        detail.set(body, acts);
        detail.focus(last);
        ResultPage {
            id,
            title,
            failed: failure.is_some(),
            detail,
        }
    }
}

impl Page for ResultPage {
    /// A report closes at once. Unattended, the log is the reader.
    fn unattended(&mut self, ctx: &mut Ctx) -> Result<Flow, String> {
        if self.failed {
            return Err(tf(
                "{{page}} needs a person at the keyboard.",
                &[("page", &self.title)],
            ));
        }
        Ok(self.detail.back(ctx).unwrap_or(Flow::Pop))
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn id(&self, _: &Ctx) -> String {
        self.id.clone()
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        self.detail.draw(area, buf, ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        let mut hints = self.detail.hints();
        hints.extend(self.detail.back_hint(false));
        hints
    }

    /// Back acts as the last row, which leaves the whole chain an action opened.
    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        if key.nav(false) == Some(Nav::Back)
            && let Some(flow) = self.detail.back(ctx)
        {
            return flow;
        }
        self.detail.key(key, ctx)
    }
}
