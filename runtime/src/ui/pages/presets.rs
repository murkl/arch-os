//! Profiles, offered once on a machine without answers. A profile only sets ordinary answers,
//! so a keypress does nothing irreversible.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::i18n::t;
use crate::ui::draw::paragraph;
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Does, Flow, Key, Page, Tone};

pub struct PresetsPage {
    list: List<usize>,
}

impl PresetsPage {
    pub fn new(ctx: &Ctx) -> PresetsPage {
        let rows = ctx.module.presets.iter().enumerate();
        let rows = rows.map(|(i, p)| Row::new(i, t(&p.title)).describe(t(&p.description)));
        let mut list = List::new(rows.collect());
        list.described = true;
        PresetsPage { list }
    }
}

impl Page for PresetsPage {
    fn title(&self) -> String {
        t("Profile")
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let text = t("Prefills every answer. Each one can be changed on the dashboard.");
        let y = paragraph(buf, area, area.y, &text, ctx.style.tone(Tone::Muted)) + 1;
        self.list.draw(
            Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y)),
            buf,
            ctx,
        );
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        vec![("↑↓", Does::Choose), ("⏎", Does::Use), ("esc", Does::Back)]
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        match self.list.key(key) {
            Picked::Open(i) => {
                let preset = &ctx.module.presets[i];
                crate::info!("profile: {}", preset.title);
                ctx.store.apply(preset);
                ctx.presets_seen = true;
                ctx.settle();
                ctx.resolve();
                ctx.save();
                super::next(ctx).in_place()
            }
            Picked::Used => Flow::Stay,
            Picked::Ignored => Flow::Ignored,
        }
    }

    fn root(&self) -> bool {
        true
    }
}
