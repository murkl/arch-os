//! Message page: a scrolling text above rows that act. Outcomes, questions, the failed optional
//! tasks and the log are all one.

use std::rc::Rc;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::script::Failure;
use crate::ui::draw::{cut, put, scrollbar, width, wrap};
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Does, Flow, Key, Nav, Page, Tone};

/// Pause before the outcome of a run takes keys, so keys typed while waiting do not dismiss it.
const SETTLE: Duration = Duration::from_millis(618);

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Field(String, String, Tone),
    Text(String, Tone),
    Heading(String),
    /// Unwrapped lines, each in its tone.
    Code(Vec<(String, Tone)>),
    Blank,
}

pub struct Act {
    pub label: String,
    /// What it does, as the footer names it while the row has the cursor.
    pub does: Does,
    /// Shown on the right of the row.
    pub note: Option<(String, Tone)>,
    pub description: String,
    pub go: Box<dyn FnMut(&mut Ctx) -> Flow>,
}

impl Act {
    pub fn new(label: impl Into<String>, go: impl FnMut(&mut Ctx) -> Flow + 'static) -> Act {
        Act {
            label: label.into(),
            does: Does::Run,
            note: None,
            description: String::new(),
            go: Box::new(go),
        }
    }

    pub fn describe(mut self, text: impl Into<String>) -> Act {
        self.description = text.into();
        self
    }

    pub fn does(mut self, does: Does) -> Act {
        self.does = does;
        self
    }
}

#[derive(Default)]
pub struct MessagePage {
    title: String,
    /// The header path restarts here.
    pub root: bool,
    body: Vec<Block>,
    /// Outcome in the margin beside the first line: a cross where it stopped, else a tick.
    stopped: Option<bool>,
    acts: Vec<Act>,
    list: List<usize>,
    /// Rows right under the text instead of at the page foot.
    inline: bool,
    /// Row that back acts as. Without one, back closes the page.
    back: Option<usize>,
    /// Opening time of a page that takes keys only after a pause.
    settling: Option<Instant>,
    scroll: usize,
    page: usize,
    /// The body overflowed in the last draw.
    overflow: bool,
    /// Body block the next draw scrolls to.
    shown: Option<usize>,
}

impl MessagePage {
    fn new(title: String, body: Vec<Block>, acts: Vec<Act>) -> MessagePage {
        let rows = acts.iter().enumerate().map(|(i, a)| {
            let row = Row::new(i, a.label.clone()).describe(a.description.clone());
            match &a.note {
                Some((text, tone)) => row.detail(text.clone(), *tone),
                None => row,
            }
        });
        let mut list = List::new(rows.collect());
        list.described = acts.iter().any(|a| !a.description.is_empty());
        MessagePage {
            title,
            body,
            acts,
            list,
            ..MessagePage::default()
        }
    }

    /// Outcome in the module's `words` or the runtime's, where it failed, further `facts` and
    /// what the tool said, then the rows. The last one leaves the page. The page opens on it,
    /// the log stands above it.
    pub fn result(
        title: String,
        words: &str,
        failure: Option<&Failure>,
        facts: Vec<(String, String)>,
        mut acts: Vec<Act>,
    ) -> MessagePage {
        let mut body = outcome(words, failure, facts);
        // The path names the action already.
        body.retain(|b| !matches!(b, Block::Field(_, value, _) if *value == title));
        let last = acts.len() - 1;
        acts.splice(last..last, log_row(failure));
        let last = acts.len() - 1;
        let mut page = MessagePage::new(title, body, acts);
        page.stopped = Some(failure.is_some());
        page.back = Some(last);
        page.list.focus(&last);
        page
    }

    /// The end of a run.
    pub fn end(
        words: &str,
        stopped: bool,
        failure: Option<&Failure>,
        facts: Vec<(String, String)>,
        acts: Vec<Act>,
    ) -> MessagePage {
        MessagePage {
            root: true,
            stopped: Some(stopped),
            settling: Some(Instant::now()),
            // One word for every outcome. The page names the outcome.
            ..MessagePage::result(t("Result"), words, failure, facts, acts)
        }
    }

    /// Yes or no. The callers open it on No, so an enter meant for the page before does not
    /// confirm. Back is a no. Untitled: the headline asks, so the header path stays on the page
    /// that asked.
    pub fn ask(
        text: &str,
        yes: bool,
        go: impl Fn(bool, &mut Ctx) -> Flow + 'static,
    ) -> MessagePage {
        let go = Rc::new(go);
        let acts = [(false, t("No")), (true, t("Yes"))].map(|(answer, label)| {
            let go = go.clone();
            Act::new(label, move |ctx| go(answer, ctx)).does(Does::Answer)
        });
        let mut page = MessagePage::new(String::new(), self::words(text), acts.into());
        page.inline = true;
        page.back = Some(0);
        page.list.focus(&usize::from(yes));
        page
    }

    /// Failed optional tasks of a finished run: title, the module's text for a chosen status and
    /// the failure. Each row opens the failure like a stopped run's.
    pub fn failures(failed: Vec<(String, Option<String>, Failure)>) -> MessagePage {
        let acts = failed.into_iter().map(|(title, said, f)| {
            Act::new(title, move |_| {
                // Untitled: the task stands among the fields, as on the page of a failed run.
                Flow::Push(Box::new(MessagePage::result(
                    String::new(),
                    &said.clone().unwrap_or_else(|| t("Failed")),
                    Some(&f),
                    Vec::new(),
                    vec![Act::new(t("Back"), |_| Flow::Pop).does(Does::Back)],
                )))
            })
            .does(Does::Open)
        });
        let mut page = MessagePage::new(t("Failed optional tasks"), Vec::new(), acts.collect());
        page.inline = true;
        page
    }

    /// The log from byte `at`, else from its end, read when the page opens: each line under its
    /// time, in the tone of its level.
    fn log(at: Option<u64>) -> MessagePage {
        let bytes = crate::log::path()
            .and_then(|path| std::fs::read(path).ok())
            .unwrap_or_default();
        let at = at.map_or(bytes.len(), |at| bytes.len().min(at as usize));
        let line = bytes[..at].iter().filter(|b| **b == b'\n').count();
        // Date, time and level stand in fixed columns, as log::write puts them.
        let body = String::from_utf8_lossy(&bytes)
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
        let mut page = MessagePage::new(t("Log"), body, Vec::new());
        page.shown = Some(line);
        page
    }

    fn settled(&self) -> bool {
        self.settling.is_none_or(|at| at.elapsed() >= SETTLE)
    }

    fn at(&self) -> Option<usize> {
        self.list.selected().and_then(|r| r.id)
    }

    /// Paging keys and the wheel move the text, and so does every moving key without rows.
    fn scrolls(&mut self, key: Key) -> bool {
        let rows = !self.acts.is_empty();
        let by = self.page.max(1);
        match key.nav(false) {
            // A text in full view leaves these keys to the answers under it.
            _ if self.inline && !self.overflow => return false,
            Some(Nav::PageUp) => self.scroll = self.scroll.saturating_sub(by),
            Some(Nav::PageDown) => self.scroll += by,
            Some(Nav::Up) if !rows || key == Key::WheelUp => {
                self.scroll = self.scroll.saturating_sub(1)
            }
            Some(Nav::Down) if !rows || key == Key::WheelDown => self.scroll += 1,
            Some(Nav::Top) if !rows => self.scroll = 0,
            Some(Nav::Bottom) if !rows => self.scroll = usize::MAX / 2,
            _ => return false,
        }
        true
    }
}

impl Page for MessagePage {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let s = &ctx.style;
        let lines = render(&self.body, area.width as usize, ctx);
        let rows = match self.acts.is_empty() {
            true => 0,
            false => self.list.height(area.width) as u16,
        };
        let gap = u16::from(rows > 0 && !lines.is_empty());
        let body_height = area.height.saturating_sub(rows + gap) as usize;
        self.page = body_height.saturating_sub(1);
        if let Some(block) = self.shown.take() {
            let above = &self.body[..block.min(self.body.len())];
            let above = render(above, area.width as usize, ctx).len();
            self.scroll = above.saturating_sub(body_height / 2);
        }
        self.scroll = self.scroll.min(lines.len().saturating_sub(body_height));
        self.overflow = lines.len() > body_height;
        if let Some(stopped) = self.stopped
            && self.scroll == 0
            && body_height > 0
            && area.x >= 2
        {
            let (glyph, tone) = if stopped {
                (s.glyphs.fail, Tone::Error)
            } else {
                (s.glyphs.ok, Tone::Ok)
            };
            put(buf, area.x - 2, area.y, glyph, 1, s.tone(tone));
        }
        for (n, spans) in lines.iter().skip(self.scroll).take(body_height).enumerate() {
            let y = area.y + n as u16;
            let mut x = area.x;
            for (text, tone, bold) in spans {
                let style = if *bold { s.bold(*tone) } else { s.tone(*tone) };
                x = put(buf, x, y, text, area.right().saturating_sub(x), style);
            }
        }
        let text = Rect::new(area.x, area.y, area.width, body_height as u16);
        scrollbar(buf, text, lines.len(), self.scroll, ctx);
        if rows > 0 {
            let rows = rows.min(area.height);
            let top = match self.inline {
                true => (lines.len().min(body_height) as u16 + gap).min(area.height - rows),
                false => area.height - rows,
            };
            self.list
                .draw(Rect::new(area.x, area.y + top, area.width, rows), buf, ctx);
        }
    }

    /// The footer names back by its row's deed, and not at all while the cursor is on that row
    /// and `⏎` names the deed already. An answer is no way to name back.
    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        if !self.settled() {
            return Vec::new();
        }
        let Some(at) = self.at() else {
            return vec![("↑↓", Does::Scroll), ("esc", Does::Back)];
        };
        let mut hints = vec![("↑↓", Does::Choose), ("⏎", self.acts[at].does)];
        if self.overflow {
            hints.push(("⇞⇟", Does::Scroll));
        }
        match self.back.map(|back| (back, self.acts[back].does)) {
            None | Some((_, Does::Answer)) => hints.push(("esc", Does::Back)),
            Some((back, _)) if back == at => {}
            Some((_, does)) => hints.push(("esc", does)),
        }
        hints
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        if !self.settled() || self.scrolls(key) {
            return Flow::Stay;
        }
        let act = match (key.nav(false), self.back) {
            (Some(Nav::Back), Some(back)) => back,
            _ => match self.list.key(key) {
                Picked::Open(i) => i,
                Picked::Used => return Flow::Stay,
                Picked::Ignored => return Flow::Ignored,
            },
        };
        (self.acts[act].go)(ctx)
    }

    fn root(&self) -> bool {
        self.root
    }

    fn animating(&self, _: &Ctx) -> bool {
        !self.settled()
    }
}

/// Row of a result page that opens the log where `failure` happened, else at its end. None
/// without a log.
fn log_row(failure: Option<&Failure>) -> Option<Act> {
    let path = crate::log::path()?;
    let at = failure.and_then(|f| f.logged);
    let mut act = Act::new(t("Log"), move |_| {
        Flow::Push(Box::new(MessagePage::log(at)))
    })
    .does(Does::Open);
    act.note = Some((path.display().to_string(), Tone::Muted));
    Some(act)
}

type Span = (String, Tone, bool);

type Line = Vec<Span>;

/// Widest label, capped at a third of the width.
fn label_width(body: &[Block], w: usize) -> usize {
    body.iter()
        .filter_map(|b| match b {
            Block::Field(l, ..) => Some(width(l)),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(w / 3)
}

fn render(body: &[Block], w: usize, ctx: &Ctx) -> Vec<Line> {
    let mark = ctx.style.glyphs.ellipsis;
    let label_width = label_width(body, w);
    let mut out: Vec<Line> = Vec::new();
    for block in body {
        match block {
            Block::Field(label, value, tone) => {
                let room = w.saturating_sub(label_width + 2).max(1);
                for (i, line) in wrap(value, room).into_iter().enumerate() {
                    let head = if i == 0 {
                        cut(label, label_width, mark)
                    } else {
                        String::new()
                    };
                    let pad = " ".repeat(label_width - width(&head) + 2);
                    out.push(vec![
                        (head + &pad, Tone::Muted, false),
                        (line, *tone, false),
                    ]);
                }
            }
            Block::Text(text, tone) => {
                out.extend(wrap(text, w).into_iter().map(|l| vec![(l, *tone, false)]))
            }
            Block::Heading(text) => out.extend(
                wrap(text, w)
                    .into_iter()
                    .map(|l| vec![(l, Tone::Normal, true)]),
            ),
            Block::Code(lines) => out.extend(
                lines
                    .iter()
                    .map(|(l, tone)| vec![(cut(l, w, mark), *tone, false)]),
            ),
            Block::Blank => out.push(Vec::new()),
        }
    }
    out
}

/// Body of every result page, the same for a run, a task and an action: the outcome in the
/// module's `words` or the runtime's, where it failed, further `facts`, then the tool's last
/// lines.
fn outcome(words: &str, failure: Option<&Failure>, facts: Vec<(String, String)>) -> Vec<Block> {
    let mut b = self::words(words);
    let fields: Vec<(String, String)> = failure
        .map(Failure::fields)
        .unwrap_or_default()
        .into_iter()
        .chain(facts)
        .collect();
    if !fields.is_empty() {
        b.push(Block::Blank);
        b.extend(
            fields
                .into_iter()
                .map(|(label, value)| Block::Field(label, value, Tone::Normal)),
        );
    }
    if let Some(f) = failure
        && !f.stderr.is_empty()
    {
        b.push(Block::Blank);
        let lines: Vec<&str> = f.stderr.lines().collect();
        b.push(Block::Code(
            lines[lines.len().saturating_sub(8)..]
                .iter()
                .map(|l| (l.to_string(), Tone::Error))
                .collect(),
        ));
    }
    b
}

/// Declared text as headline and body.
fn words(text: &str) -> Vec<Block> {
    let (head, body) = crate::spec::text::split(text);
    let mut b = vec![Block::Heading(head.to_string())];
    if !body.is_empty() {
        b.push(Block::Blank);
        b.push(Block::Text(body.to_string(), Tone::Normal));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_reads_where_then_what_the_tool_said() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let f = Failure {
            module: "Installer".into(),
            unit: "Partition the disk".into(),
            script: "installer/tasks/partition.sh".into(),
            line: 12,
            code: 3,
            command: "sgdisk -o /dev/sda".into(),
            stderr: "sgdisk: no such device".into(),
            ..Failure::default()
        };
        let blocks = outcome("Failed", Some(&f), Vec::new());
        assert_eq!(blocks[0], Block::Heading("Failed".into()));
        assert_eq!(
            blocks[2],
            Block::Field("Task".into(), "Partition the disk".into(), Tone::Normal)
        );
        assert_eq!(
            blocks[3],
            Block::Field(
                "Script".into(),
                "installer/tasks/partition.sh:12".into(),
                Tone::Normal
            )
        );
        assert!(matches!(&blocks[7], Block::Code(lines) if lines[0].0 == "sgdisk: no such device"));
    }
}
