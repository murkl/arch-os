//! Detail page: a scrolling body above fixed action rows.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::draw::{cut, put, scrollbar, width, wrap};
use super::list::{Lead, List, Picked, Row};
use super::{Ctx, Does, Flow, Key, Nav, Tone};
use crate::script::Failure;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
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
    pub lead: Lead,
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
            lead: Lead::None,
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
pub struct Detail {
    pub body: Vec<Block>,
    /// Outcome in the margin beside the first line: a cross where it stopped, else a tick.
    pub stopped: Option<bool>,
    acts: Vec<Act>,
    list: List<usize>,
    scroll: usize,
    page: usize,
    /// The body overflowed in the last draw.
    overflow: bool,
    /// Body block the next draw scrolls to.
    shown: Option<usize>,
}

impl Detail {
    pub fn set(&mut self, body: Vec<Block>, acts: Vec<Act>) {
        self.body = body;
        self.list.described = acts.iter().any(|a| !a.description.is_empty());
        let rows = acts
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let mut row = Row::new(i, a.label.clone()).describe(a.description.clone());
                row.lead = a.lead;
                match &a.note {
                    Some((text, tone)) => row.detail(text.clone(), *tone),
                    None => row,
                }
            })
            .collect();
        self.list.set(rows);
        self.acts = acts;
    }

    /// Opens with body block `block` in the middle.
    pub fn show(&mut self, block: usize) {
        self.shown = Some(block);
    }

    pub fn focus(&mut self, index: usize) {
        self.list.focus(&index);
    }

    pub fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        let scroll_only = self.acts.is_empty();
        match key.nav(false) {
            Some(Nav::PageUp) => self.scroll = self.scroll.saturating_sub(self.page.max(1)),
            Some(Nav::PageDown) => self.scroll += self.page.max(1),
            Some(Nav::Up) if scroll_only || key == Key::WheelUp => {
                self.scroll = self.scroll.saturating_sub(1)
            }
            Some(Nav::Down) if scroll_only || key == Key::WheelDown => self.scroll += 1,
            Some(Nav::Top) if scroll_only => self.scroll = 0,
            Some(Nav::Bottom) if scroll_only => self.scroll = usize::MAX / 2,
            _ => {
                return match self.list.key(key) {
                    Picked::Open(i) => (self.acts[i].go)(ctx),
                    Picked::Used => Flow::Stay,
                    Picked::Ignored => Flow::Ignored,
                };
            }
        }
        Flow::Stay
    }

    /// The body overflowed in the last draw. A page that embeds it hands it the paging keys.
    pub fn overflows(&self) -> bool {
        self.overflow
    }

    /// Scrolls the body with the paging keys and the wheel, whatever else the page does.
    pub fn pages(&mut self, key: Key) -> bool {
        let by = self.page.max(1);
        match key {
            Key::PageUp => self.scroll = self.scroll.saturating_sub(by),
            Key::PageDown => self.scroll += by,
            Key::WheelUp => self.scroll = self.scroll.saturating_sub(1),
            Key::WheelDown => self.scroll += 1,
            _ => return false,
        }
        true
    }

    /// Back acts as the last row.
    pub fn back(&mut self, ctx: &mut Ctx) -> Option<Flow> {
        self.acts.last_mut().map(|act| (act.go)(ctx))
    }

    /// The footer's esc as the last row's deed. Left out while the cursor is on that row and
    /// `⏎` names the deed already.
    pub fn back_hint(&self, hidden: bool) -> Option<(&'static str, Does)> {
        let last = self.acts.len().checked_sub(1)?;
        let at = self.list.selected().and_then(|r| r.id).unwrap_or(0);
        (hidden || at != last).then(|| ("esc", self.acts[last].does))
    }

    /// Body lines at `width`.
    pub fn height(&self, width: u16, ctx: &Ctx) -> u16 {
        render(&self.body, width as usize, ctx).len() as u16
    }

    pub fn hints(&self) -> Vec<(&'static str, Does)> {
        let mut h = Vec::new();
        if self.acts.is_empty() {
            if self.overflow {
                h.push(("↑↓", Does::Scroll));
            }
            h.push(("⏎", Does::Continue));
        } else {
            h.push(("↑↓", Does::Choose));
            let at = self.list.selected().and_then(|r| r.id).unwrap_or(0);
            h.push(("⏎", self.acts[at].does));
            if self.overflow {
                h.push(("⇞⇟", Does::Scroll));
            }
        }
        h
    }

    pub fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        let s = &ctx.style;
        let acts_height = if self.acts.is_empty() {
            0
        } else {
            self.list.height(area.width) as u16 + 1
        };
        let body_height = area.height.saturating_sub(acts_height) as usize;
        let lines = render(&self.body, area.width as usize, ctx);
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
        let rest = Rect::new(area.x, area.y, area.width, body_height as u16);
        scrollbar(buf, rest, lines.len(), self.scroll, ctx);
        if !self.acts.is_empty() {
            let rows = acts_height.saturating_sub(1).min(area.height);
            self.list.draw(
                Rect::new(area.x, area.y + area.height - rows, area.width, rows),
                buf,
                ctx,
            );
        }
    }
}

pub type Span = (String, Tone, bool);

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
pub fn outcome(words: &str, failure: Option<&Failure>, facts: Vec<(String, String)>) -> Vec<Block> {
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
pub fn words(text: &str) -> Vec<Block> {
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

    fn drawn(d: &mut Detail, area: Rect, ctx: &Ctx) -> Vec<String> {
        let mut buf = Buffer::empty(Rect::new(0, 0, area.right() + 2, area.bottom()));
        d.draw(area, &mut buf, ctx);
        (0..buf.area.height)
            .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn facts_longer_than_their_room_scroll_while_the_actions_stay() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (mut app, _, _) = crate::ui::app::tests::app(true);
        let mut d = Detail::default();
        let body = (0..50)
            .map(|i| Block::Text(format!("line {i}"), Tone::Normal))
            .collect();
        d.set(
            body,
            vec![
                Act::new("Go", |_| Flow::Stay),
                Act::new("Other", |_| Flow::Stay),
            ],
        );
        let area = Rect::new(2, 0, 30, 10);
        let rows = drawn(&mut d, area, &app.ctx);
        assert!(
            rows[0].contains("line 0") && rows[6].contains("line 6"),
            "{rows:#?}"
        );
        assert!(d.hints().iter().any(|(k, _)| *k == "⇞⇟"));
        d.key(Key::WheelDown, &mut app.ctx);
        let rows = drawn(&mut d, area, &app.ctx);
        assert!(rows[0].contains("line 1"), "{rows:#?}");
        assert!(
            rows[8].starts_with("▶") && rows[8].contains("Go"),
            "the action stays chosen: {rows:#?}"
        );
        d.key(Key::PageDown, &mut app.ctx);
        assert!(drawn(&mut d, area, &app.ctx)[0].contains("line 7"));
    }

    #[test]
    fn a_failure_reads_where_then_what_the_tool_said() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let f = Failure {
            module: "Installer".into(),
            unit: "Partition the disk".into(),
            script: "installer/tasks/partition/task.sh".into(),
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
                "installer/tasks/partition/task.sh:12".into(),
                Tone::Normal
            )
        );
        assert!(matches!(&blocks[7], Block::Code(lines) if lines[0].0 == "sgdisk: no such device"));
    }
}
