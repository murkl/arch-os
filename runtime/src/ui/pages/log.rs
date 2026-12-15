//! The log, read when the page opens: each line under its time, in the tone of its level.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::script::Failure;
use crate::ui::detail::{Act, Block, Detail};
use crate::ui::{Ctx, Does, Flow, Key, Page, Tone};

pub struct LogPage {
    detail: Detail,
}

impl LogPage {
    /// Opens at byte `at` of the log, else at its end.
    fn new(at: Option<u64>) -> LogPage {
        let bytes = crate::log::path()
            .and_then(|path| std::fs::read(path).ok())
            .unwrap_or_default();
        let at = at.map_or(bytes.len(), |at| bytes.len().min(at as usize));
        let line = bytes[..at].iter().filter(|b| **b == b'\n').count();
        let text = String::from_utf8_lossy(&bytes);
        // Date, time and level stand in fixed columns, as log::write puts them.
        let body: Vec<Block> = text
            .lines()
            .map(
                |line| match (line.get(11..19), line.get(20..26), line.get(26..)) {
                    (Some(time), Some(level), Some(words)) => {
                        let tone = match level.trim_end() {
                            "ERROR" => Tone::Error,
                            "WARN" => Tone::Warn,
                            _ => Tone::Normal,
                        };
                        Block::Field(time.into(), words.into(), tone)
                    }
                    _ => Block::Text(line.into(), Tone::Normal),
                },
            )
            .collect();
        let mut detail = Detail::default();
        detail.show(line);
        detail.set(body, Vec::new());
        LogPage { detail }
    }
}

/// Row of a result page that opens the log where `failure` happened, else at its end. None
/// without a log.
pub fn row(failure: Option<&Failure>) -> Option<Act> {
    let path = crate::log::path()?;
    let at = failure.and_then(|f| f.logged);
    let mut act =
        Act::new(t("Log"), move |_| Flow::Push(Box::new(LogPage::new(at)))).does(Does::Open);
    act.note = Some((path.display().to_string(), Tone::Muted));
    Some(act)
}

impl Page for LogPage {
    fn title(&self) -> String {
        t("Log")
    }

    fn id(&self, _: &Ctx) -> String {
        "log".into()
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        self.detail.draw(area, buf, ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        vec![("↑↓", Does::Scroll), ("esc", Does::Back)]
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        self.detail.key(key, ctx)
    }
}
