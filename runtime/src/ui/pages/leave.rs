//! Leave page: the shutdown rows, then closing the program, which a kiosk restarts.
//! Nothing stops until a row is chosen, and the row runs once everything behind has stopped. A
//! running run leads with the way back to it, so enter alone stops nothing.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::spec::Action;
use crate::ui::draw::{paragraph, waiting};
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Back,
    Action(&'static Action),
    Exit,
}

/// Keys of the bare page, in English like the language page's, which is all it opens over.
const KEYS: &[(&str, Does)] = &[("↑↓", Does::Choose), ("⏎", Does::Run), ("esc", Does::Back)];

pub struct LeavePage {
    list: List<Way>,
    /// Opened over the bare first page, so drawn bare too.
    bare: bool,
    /// Chosen row, while everything behind stops.
    doing: Option<Way>,
}

impl LeavePage {
    pub fn new(ctx: &Ctx, bare: bool, running: bool) -> LeavePage {
        LeavePage {
            list: ways(ctx, bare, running),
            bare,
            doing: None,
        }
    }
}

impl Page for LeavePage {
    fn title(&self) -> String {
        t("Leave")
    }

    fn leaving(&self) -> bool {
        true
    }

    fn bare(&self) -> bool {
        self.bare
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        if let Some(way) = self.doing {
            waiting(buf, area, &label(way, ctx), ctx);
            return;
        }
        if self.bare {
            super::language::bare(buf, area, ctx, None, &mut self.list, KEYS);
            return;
        }
        let mut y = area.y;
        if ctx.behind {
            y = paragraph(
                buf,
                area,
                y,
                &t("The run continues in the background. Any choice here stops it."),
                ctx.style.tone(Tone::Warn),
            ) + 1;
        }
        self.list.draw(
            Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y)),
            buf,
            ctx,
        );
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        if self.doing.is_some() {
            return Vec::new();
        }
        let enter = match self.list.selected().and_then(|r| r.id) {
            Some(Way::Back) => Does::Back,
            _ => Does::Run,
        };
        vec![("↑↓", Does::Choose), ("⏎", enter), ("esc", Does::Back)]
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        if self.doing.is_some() {
            return Flow::Stay;
        }
        match self.list.key(key) {
            Picked::Open(Way::Back) => Flow::Pop,
            Picked::Open(way) => {
                self.doing = Some(way);
                ctx.halt = Some(ctx.page_id());
                Flow::Stay
            }
            Picked::Used => Flow::Stay,
            Picked::Ignored if key == Key::Char('q') || key.nav(false) == Some(Nav::Back) => {
                Flow::Pop
            }
            Picked::Ignored => Flow::Ignored,
        }
    }

    /// Nothing runs behind this page any more, so the row does.
    fn data(&mut self, _: Data, ctx: &mut Ctx) -> Flow {
        // No run is left to go back to, should the row fail.
        self.list = ways(ctx, self.bare, false);
        match self.doing.take() {
            Some(Way::Action(action)) => super::action::open(ctx, action),
            _ => {
                crate::info!("exit");
                Flow::Quit
            }
        }
    }

    fn animating(&self, _: &Ctx) -> bool {
        self.doing.is_some()
    }
}

/// The ways out, behind the way back while a run goes on.
fn ways(ctx: &Ctx, bare: bool, running: bool) -> List<Way> {
    let mut rows: Vec<Row<Way>> = Vec::new();
    if running {
        rows.push(Row::new(Way::Back, label(Way::Back, ctx)));
    }
    rows.extend(
        ctx.rows(&crate::spec::LEAVE).into_iter().map(|a| {
            Row::new(Way::Action(a), label(Way::Action(a), ctx)).describe(t(&a.description))
        }),
    );
    let help = if ctx.kiosk {
        t("Restarts this program. All answers are kept.")
    } else {
        t("Closes this program. The machine keeps running.")
    };
    rows.push(Row::new(Way::Exit, label(Way::Exit, ctx)).describe(help));
    let mut list = List::new(rows);
    list.described = !bare;
    list
}

/// Row name, also shown while everything behind stops.
fn label(way: Way, ctx: &Ctx) -> String {
    match way {
        Way::Back => t("Back to the run"),
        Way::Action(action) => t(&action.title),
        Way::Exit if ctx.kiosk => t("Start over"),
        Way::Exit => t("Exit"),
    }
}
