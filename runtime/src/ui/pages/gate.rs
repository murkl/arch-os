//! Requirements gate: checks in order and stops on the first failure, rechecking every few
//! seconds. Enter opens that action's fallback.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::spec::Action;
use crate::ui::draw::{paragraph, put, waiting};
use crate::ui::pages::Then;
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

/// Recheck interval: short enough that a plugged-in cable passes before anyone presses r, long
/// enough that a network check is no load.
const EVERY: Duration = Duration::from_secs(5);

pub struct GatePage {
    at: usize,
    /// The current check failed, with its fallback where this machine has one.
    refused: Option<Option<&'static Action>>,
    checking: bool,
    /// Current round. Results of an older one are ignored.
    round: u64,
    asked: Instant,
    /// The fallback opened by itself once. Reopening it on every return would make the gate
    /// unreachable.
    opened: bool,
    /// The chain that opened the gate and goes on behind it.
    then: Then,
}

pub struct Said {
    round: u64,
    /// On a no the check's own words for the log, the page shows the module's, and the fallback
    /// this machine has.
    no: Option<(String, Option<&'static Action>)>,
}

impl GatePage {
    pub fn new(then: Then) -> GatePage {
        GatePage {
            then,
            at: 0,
            refused: None,
            checking: false,
            round: 0,
            asked: Instant::now(),
            opened: false,
        }
    }

    fn action(&self, ctx: &Ctx) -> &'static Action {
        ctx.module.named(&ctx.module.requires)[self.at]
    }

    /// Starts a new round for the current check and its fallback's availability.
    fn check(&mut self, ctx: &mut Ctx) {
        self.round += 1;
        self.checking = true;
        self.asked = Instant::now();
        let round = self.round;
        let action = self.action(ctx);
        let env = ctx.env();
        let fallback = super::action::fallback(action, ctx);
        ctx.spawn(move || {
            let no = crate::script::guard(&action.run, &env).err();
            Data::Said(Said {
                round,
                no: no.map(|why| (why, fallback())),
            })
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
        let action = self.action(ctx);
        let Some(fallback) = &self.refused else {
            waiting(buf, area, &t(&action.title), ctx);
            return;
        };
        let why = ctx.expand(&t(action.error.as_deref().unwrap_or_default()));
        put(buf, area.x, area.y, s.glyphs.fail, 1, s.tone(Tone::Error));
        let text = Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        let y = paragraph(buf, text, area.y, &why, s.bold(Tone::Normal));
        if let Some(fb) = fallback {
            paragraph(buf, text, y + 1, &t(&fb.description), s.tone(Tone::Muted));
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        match &self.refused {
            None => vec![("esc", Does::Back)],
            Some(Some(_)) => vec![("⏎", Does::Open), ("r", Does::Reload), ("esc", Does::Back)],
            Some(None) => vec![("r", Does::Reload), ("esc", Does::Back)],
        }
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        let Some(fallback) = self.refused else {
            return match key {
                Key::Esc | Key::Ctrl('c') => Flow::Ignored,
                _ => Flow::Stay,
            };
        };
        match key.nav(false) {
            Some(Nav::Open) => match fallback {
                Some(fallback) => super::action::open(ctx, fallback),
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
        let Some((why, fallback)) = said.no else {
            self.refused = None;
            self.opened = false;
            if self.at + 1 < ctx.module.requires.len() {
                self.at += 1;
                self.check(ctx);
                return Flow::Stay;
            }
            ctx.gated = true;
            return super::after(&self.then, ctx).in_place();
        };
        crate::info!("{} said no: {why}", self.action(ctx).id);
        self.refused = Some(fallback);
        // A fallback with questions opens at once. One that would run waits for enter as consent.
        if let Some(fb) = fallback
            && !self.opened
            && !fb.inputs.is_empty()
        {
            self.opened = true;
            return super::action::open(ctx, fb);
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
