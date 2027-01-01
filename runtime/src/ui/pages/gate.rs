//! Gate before the questions and the run: what the script demands of this machine, checked
//! again every few seconds. Without internet, enter opens the action that connects.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::spec::{Action, CONNECT, OFFLINE};
use crate::ui::draw::{paragraph, put, waiting};
use crate::ui::pages::Then;
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

/// Recheck interval: short enough that a plugged-in cable passes before anyone presses r, long
/// enough that a network check is no load.
const EVERY: Duration = Duration::from_secs(5);

pub struct GatePage {
    refused: Option<No>,
    checking: bool,
    /// Current round. Results of an older one are ignored.
    round: u64,
    asked: Instant,
    /// The way to connect opened by itself once. Reopening it on every return would make the gate
    /// unreachable.
    opened: bool,
    /// The chain that opened the gate and goes on behind it.
    then: Then,
}

/// The machine's no in the script's words, and the action this machine connects with where
/// internet is what it lacks.
struct No {
    why: String,
    connect: Option<&'static Action>,
}

pub struct Said {
    round: u64,
    no: Option<No>,
}

impl GatePage {
    pub fn new(then: Then) -> GatePage {
        GatePage {
            then,
            refused: None,
            checking: false,
            round: 0,
            asked: Instant::now(),
            opened: false,
        }
    }

    fn connect(&self) -> Option<&'static Action> {
        self.refused.as_ref().and_then(|no| no.connect)
    }

    /// Starts a new round.
    fn check(&mut self, ctx: &mut Ctx) {
        self.round += 1;
        self.checking = true;
        self.asked = Instant::now();
        let round = self.round;
        let env = ctx.env();
        let connect = super::action::first(&CONNECT, ctx);
        ctx.spawn(move || {
            let no = crate::script::refused(&env).map(|(status, why)| No {
                why,
                connect: (status == OFFLINE).then(connect).flatten(),
            });
            Data::Said(Said { round, no })
        });
    }
}

impl Page for GatePage {
    fn title(&self) -> String {
        String::new()
    }

    fn opened(&mut self, ctx: &mut Ctx) -> Flow {
        self.check(ctx);
        Flow::Stay
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let s = ctx.style;
        let Some(no) = &self.refused else {
            waiting(buf, area, &t("Checking"), ctx);
            return;
        };
        put(buf, area.x, area.y, s.glyphs.fail, 1, s.tone(Tone::Error));
        let text = Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        let y = paragraph(buf, text, area.y, &t(&no.why), s.bold(Tone::Normal));
        if let Some(action) = no.connect {
            paragraph(
                buf,
                text,
                y + 1,
                &t(&action.description),
                s.tone(Tone::Muted),
            );
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        let mut hints = vec![("esc", Does::Back)];
        if self.refused.is_some() {
            hints.insert(0, ("r", Does::Reload));
        }
        if self.connect().is_some() {
            hints.insert(0, ("⏎", Does::Open));
        }
        hints
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        if self.refused.is_none() {
            return match key {
                Key::Esc | Key::Ctrl('c') => Flow::Ignored,
                _ => Flow::Stay,
            };
        }
        match key.nav(false) {
            Some(Nav::Open) => match self.connect() {
                Some(action) => super::action::open(ctx, action),
                None => Flow::Stay,
            },
            Some(Nav::Back | Nav::Quit) => Flow::Ignored,
            _ if key == Key::Char('r') => {
                self.check(ctx);
                Flow::Stay
            }
            _ => Flow::Stay,
        }
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        let Data::Said(said) = data else {
            return Flow::Stay;
        };
        if said.round != self.round {
            return Flow::Stay;
        }
        self.checking = false;
        self.refused = said.no;
        let Some(no) = &self.refused else {
            ctx.gated = true;
            return super::after(&self.then, ctx).in_place();
        };
        crate::info!("machine refused: {}", no.why);
        // A choice of networks opens at once.
        if let Some(action) = no.connect
            && !self.opened
        {
            self.opened = true;
            return super::action::open(ctx, action);
        }
        Flow::Stay
    }

    fn tick(&mut self, ctx: &mut Ctx) -> Flow {
        if self.refused.is_some() && !self.checking && self.asked.elapsed() >= EVERY {
            self.check(ctx);
        }
        Flow::Stay
    }

    fn root(&self) -> bool {
        true
    }

    fn resumed(&mut self, ctx: &mut Ctx) -> Flow {
        self.check(ctx);
        Flow::Stay
    }

    fn animating(&self, _: &Ctx) -> bool {
        self.checking || self.refused.is_some()
    }

    fn pace(&self) -> Duration {
        if self.checking {
            crate::ui::BEAT
        } else {
            Duration::from_millis(500)
        }
    }
}
