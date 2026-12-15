//! Opened action: a page per input, confirmation, script run and report. On failure its
//! fallback opens over its pages.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::Then;
use super::message::{Act, MessagePage};
use crate::i18n::t;
use crate::script::{self, Event, Failure, Session};
use crate::spec::{Action, LEAVE};
use crate::ui::draw::waiting;
use crate::ui::{Ctx, Data, Does, Flow, Key, Page};

pub fn open(ctx: &mut Ctx, action: &'static Action) -> Flow {
    crate::info!("action {}", action.id);
    Flow::Push(page(ctx, action, 0, 0))
}

/// Page of input `next`, each pushed on the one before, then the run. `depth` counts the pages
/// before, so the run knows how many to pop.
pub fn page(ctx: &Ctx, action: &'static Action, next: usize, depth: usize) -> Box<dyn Page> {
    let depth = depth + 1;
    let mut inputs = action.inputs.iter().enumerate().skip(next);
    if let Some((i, input)) = inputs.find(|(_, s)| ctx.store.applies(&s.when)) {
        let then = Then::Action {
            action,
            next: i + 1,
            depth,
        };
        return super::ask(input, then);
    }
    let Some(confirm) = &action.confirm else {
        return Box::new(ActionPage::new(action, depth));
    };
    Box::new(MessagePage::ask(
        &ctx.expand(&t(confirm)),
        false,
        move |yes, ctx| {
            if yes {
                return Flow::Replace(Box::new(ActionPage::new(action, depth)));
            }
            ctx.store.forget();
            Flow::PopN(depth)
        },
    ))
}

/// The first fallback of an action this machine has, asked off the drawing thread. Asked anew:
/// what the dashboard last saw may be older than a cable plugged in.
pub fn fallback(
    action: &'static Action,
    ctx: &Ctx,
) -> impl FnOnce() -> Option<&'static Action> + Send + 'static {
    let env = ctx.env();
    let named = ctx.module.named(&action.on_failure);
    move || {
        let has = |fb: &Action| fb.requires.iter().all(|c| script::guard(c, &env).is_ok());
        named.into_iter().find(|fb| has(fb))
    }
}

pub struct ActionPage {
    action: &'static Action,
    /// Pages to pop on success, this one included.
    depth: usize,
    session: Option<Session>,
}

impl ActionPage {
    fn new(action: &'static Action, depth: usize) -> ActionPage {
        ActionPage {
            action,
            depth,
            session: None,
        }
    }

    /// The result page, which leaves the whole chain the action opened.
    fn result(&self, words: &str, failure: Option<&Failure>) -> Flow {
        let depth = self.depth;
        let (label, does) = match failure {
            None => (t("Continue"), Does::Continue),
            Some(_) => (t("Back"), Does::Back),
        };
        Flow::Replace(Box::new(MessagePage::result(
            t(&self.action.title),
            words,
            failure,
            Vec::new(),
            vec![Act::new(label, move |_| Flow::PopN(depth)).does(does)],
        )))
    }
}

impl Page for ActionPage {
    fn title(&self) -> String {
        t(&self.action.title)
    }

    fn opened(&mut self, ctx: &mut Ctx) -> Flow {
        let step = ctx.step(&t(&self.action.title), true, self.action.run.clone());
        if self.action.tty && !ctx.store.dry_run() {
            // The UI yields the terminal while this step runs.
            let env = ctx.env();
            let job = Box::new(move || script::handover(&step, &env));
            ctx.handover = Some((ctx.page_id(), job));
        } else {
            self.session = ctx.run(step, ctx.env(), Duration::ZERO);
        }
        Flow::Stay
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        waiting(buf, area, &t(&self.action.title), ctx);
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        Vec::new()
    }

    fn key(&mut self, key: Key, _: &mut Ctx) -> Flow {
        match key {
            Key::Ctrl('c') => Flow::Ignored,
            _ => Flow::Stay,
        }
    }

    /// Success pops the action's pages or opens the report. Failure opens the fallback in its
    /// place, else the failure page.
    fn run(&mut self, event: Event, ctx: &mut Ctx) -> Flow {
        let Event::Exit(result) = event else {
            return Flow::Stay;
        };
        // Typed inputs are forgotten right after use, success or not.
        ctx.store.forget();
        self.session = None;
        let Err(f) = result else {
            crate::info!("action {}: done", self.action.id);
            // The machine goes down, and the program with it.
            if LEAVE.contains(&self.action.id.as_str()) {
                return Flow::Quit;
            }
            ctx.recheck.set(true);
            let Some(report) = &self.action.report else {
                return Flow::PopN(self.depth);
            };
            // The report shows what the script wrote, so the answer file is reloaded first.
            if let Err(e) = ctx.store.load() {
                crate::warn!("{}: {e}", ctx.store.path().display());
            }
            return self.result(&ctx.expand(&t(report)), None);
        };
        crate::error!("{f}");
        if let Some(words) = ctx.told(&self.action.errors, &f) {
            return self.result(&words, Some(&f));
        }
        let fallback = fallback(self.action, ctx);
        ctx.spawn(move || Data::Fallback(Box::new(f), fallback()));
        Flow::Stay
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        match data {
            Data::Fallback(_, Some(fallback)) => {
                crate::info!("action {}: opens {}", self.action.id, fallback.id);
                Flow::Replace(page(ctx, fallback, 0, self.depth - 1))
            }
            // In the action's own words, else the runtime's.
            Data::Fallback(f, None) => {
                let said = self.action.error.as_ref().map(|e| ctx.expand(&t(e)));
                self.result(&said.unwrap_or_else(|| t("Failed")), Some(&f))
            }
            _ => Flow::Stay,
        }
    }

    fn holds(&self) -> bool {
        true
    }

    fn running(&self) -> bool {
        self.session.is_some()
    }

    fn stop(&mut self, _: &mut Ctx) -> (Option<Session>, Flow) {
        (self.session.take(), Flow::Stay)
    }

    fn animating(&self, _: &Ctx) -> bool {
        true
    }
}
