//! Page stack, shared context and the keys no page handles.

use ratatui::Frame;
use std::sync::mpsc::Sender;
use std::time::Duration;

use super::{Ctx, Data, Does, Flow, Key, Msg, Nav, Page, PageId, Style, draw, pages};
use crate::cli::Start;
use crate::store::Store;

/// Time between two status checks, each a request to a mirror.
const EVERY: Duration = Duration::from_secs(30);

pub struct App {
    pages: Vec<(PageId, Box<dyn Page>)>,
    next: PageId,
    /// Flow of a page that moved on while covered, applied once it is on top again. With a
    /// replacement waiting, the page is over.
    waiting: Vec<(PageId, Flow)>,
    pub ctx: Ctx,
    quit: bool,
    /// Wakes the status check to reread right after an action.
    poke: Option<Sender<()>>,
}

impl App {
    pub fn new(
        start: Start,
        dir: &std::path::Path,
        tx: Sender<Msg>,
        console: bool,
    ) -> std::io::Result<App> {
        let mut store = Store::new(start.module, dir, start.dry_run);
        store.load()?;
        let first = store.untouched();
        // Without a log the program still runs, and a failure page names no log.
        let _ = crate::log::init(store.log());
        crate::info!(
            "{} {}",
            crate::i18n::t(&start.module.title),
            crate::version::version()
        );
        // A saved language applies at once, as its catalog's code, so a locale written by hand
        // speaks the same language to the interface and the scripts. Otherwise English stays until
        // the language page asks, or for good where there is only one.
        let code = crate::i18n::matched(&store.language);
        let settled = code.is_some();
        store.language = code.unwrap_or(crate::i18n::SOURCE).to_string();
        if settled {
            crate::i18n::set(&store.language);
        }
        let ctx = Ctx {
            module: start.module,
            store,
            style: Style::new(console),
            kiosk: start.kiosk,
            status: None,
            offered: Default::default(),
            first,
            gated: false,
            presets_seen: false,
            wizard: 0,
            answered: None,
            halt: None,
            behind: false,
            recheck: Default::default(),
            cursor: Default::default(),
            handover: None,
            pending: Default::default(),
            tx,
            page: 0,
        };
        let mut app = App {
            pages: Vec::new(),
            next: 0,
            waiting: Vec::new(),
            ctx,
            quit: false,
            poke: None,
        };
        app.push(Box::new(pages::dashboard::DashboardPage::new()));
        if !settled && crate::i18n::langs().len() > 1 {
            app.push(Box::new(pages::language::LanguagePage::new(
                pages::Then::Opening,
            )));
        }
        app.push(Box::new(pages::splash::SplashPage::new()));
        Ok(app)
    }

    /// Starts background work once the first frame is on screen: requirement checks, values read
    /// off the machine, reapplied answers and the status check.
    pub fn start(&mut self) {
        self.ctx.look();
        self.ctx.resolve();
        self.ctx.settle();
        let (poke, poked) = std::sync::mpsc::channel::<()>();
        self.poke = Some(poke);
        let (tx, check) = (self.ctx.tx.clone(), &crate::spec::loaded().online);
        let env = self.ctx.store.env();
        std::thread::spawn(move || {
            loop {
                let pass = crate::script::run(check, &env).is_ok();
                if tx.send(Msg::Status(pass)).is_err() {
                    return;
                }
                if poked.recv_timeout(EVERY) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                {
                    return;
                }
            }
        });
    }

    fn push(&mut self, page: Box<dyn Page>) {
        self.next += 1;
        self.pages.push((self.next, page));
    }

    fn open(&mut self, page: Box<dyn Page>) {
        self.push(page);
        let (id, page) = self.pages.last_mut().expect("just pushed");
        self.ctx.page = *id;
        let flow = page.opened(&mut self.ctx);
        self.apply(flow);
    }

    pub fn done(&self) -> bool {
        self.quit
    }

    /// Next tick: the top page's animation beat, the spinner beat while busy, else idle.
    pub fn wake(&self, now: std::time::Instant) -> std::time::Instant {
        let page = self.pages.last().map(|(_, p)| p);
        let pace = match page {
            Some(p) if p.animating(&self.ctx) => p.pace(),
            _ if self.ctx.busy() => super::BEAT,
            _ => super::IDLE,
        };
        super::next_beat(now, pace)
    }

    pub fn handle(&mut self, msg: Msg) {
        let top = self.pages.last().map(|(id, _)| *id).unwrap_or(0);
        let typing = self.pages.last().is_some_and(|(_, p)| p.typing());
        let msg = match msg {
            Msg::Held(key) if key.repeats(typing) => Msg::Key(key),
            Msg::Held(_) => return,
            // Outside a text box the letters would act as keys, `q` among them.
            Msg::Paste(text) => {
                if typing {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        // The page a character opened did not ask for the rest.
                        if self.pages.last().map(|(id, _)| *id) != Some(top) {
                            break;
                        }
                        self.handle(Msg::Key(Key::Char(c)));
                    }
                }
                return;
            }
            msg => msg,
        };
        match msg {
            Msg::Key(key) => {
                self.ctx.page = top;
                let (_, page) = self.pages.last_mut().expect("the dashboard stays");
                let typing = page.typing();
                let holds = page.holds();
                let flow = match page.key(key, &mut self.ctx) {
                    Flow::Ignored => match key.nav(typing) {
                        Some(Nav::Back) if holds || self.pages.len() == 1 => self.exit(),
                        Some(Nav::Back) => Flow::Pop,
                        Some(Nav::Quit) => self.exit(),
                        _ => Flow::Stay,
                    },
                    flow => flow,
                };
                self.apply(flow);
            }
            // Every page, so work behind the top page goes on.
            Msg::Tick => {
                let ids: Vec<PageId> = self.pages.iter().map(|(id, _)| *id).collect();
                for id in ids {
                    self.deliver(id, |page, ctx| page.tick(ctx));
                }
            }
            Msg::Resize | Msg::Held(_) | Msg::Paste(_) => {}
            Msg::Data(id, data) => {
                self.ctx
                    .pending
                    .set(self.ctx.pending.get().saturating_sub(1));
                self.deliver(id, |page, ctx| page.data(data, ctx));
            }
            Msg::Run(id, event) => self.deliver(id, |page, ctx| page.run(event, ctx)),
            Msg::Status(pass) => {
                // What a requirement said may rest on the same state, such as a cable.
                if self.ctx.status.is_some_and(|was| was != pass) {
                    self.ctx.look();
                }
                self.ctx.status = Some(pass);
            }
            Msg::Offered(id, yes) => {
                self.ctx.offered.insert(id, yes);
            }
            Msg::Resolved(name, value) => self.ctx.store.set(&name, &value),
            // A warning only where it cuts work short. Idle, it is the program's ordinary end,
            // as a machine shutting down brings it.
            Msg::Stop => {
                if (0..self.pages.len()).any(|i| self.working(i)) {
                    crate::warn!("stopped by a signal");
                } else {
                    crate::info!("stopped by a signal");
                }
                self.apply(Flow::Quit);
            }
        }
        if let Some(by) = self.ctx.halt.take() {
            let mut scripts: Vec<crate::script::Session> = Vec::new();
            for i in 0..self.pages.len() {
                if !self.working(i) {
                    continue;
                }
                let (id, page) = &mut self.pages[i];
                let (script, flow) = page.stop(&mut self.ctx);
                // What a run asked for before the stop is void, also between two scripts.
                self.waiting.retain(|(w, _)| w != id);
                if !matches!(flow, Flow::Stay) {
                    self.waiting.push((*id, flow));
                }
                scripts.extend(script);
            }
            self.ctx.page = by;
            self.ctx.spawn(move || {
                for script in &scripts {
                    script.stop();
                }
                Data::Halted
            });
        }
        if self.ctx.recheck.replace(false)
            && let Some(poke) = &self.poke
        {
            let _ = poke.send(());
        }
    }

    /// Whether work of the page at `i` goes on, which leaving stops.
    fn working(&self, i: usize) -> bool {
        self.pages[i].1.running() && !self.over(self.pages[i].0)
    }

    fn over(&self, id: PageId) -> bool {
        let replaced = |(w, flow): &(PageId, Flow)| *w == id && matches!(flow, Flow::Replace(_));
        self.waiting.iter().any(replaced)
    }

    /// Hands a result to the page that asked. A covered page's flow waits until it is on top again.
    fn deliver(&mut self, id: PageId, f: impl FnOnce(&mut Box<dyn Page>, &mut Ctx) -> Flow) {
        if self.over(id) {
            return;
        }
        let top = self.pages.last().map(|(i, _)| *i);
        let Some((_, page)) = self.pages.iter_mut().find(|(i, _)| *i == id) else {
            return;
        };
        self.ctx.page = id;
        match f(page, &mut self.ctx) {
            Flow::Stay | Flow::Ignored => {}
            flow if top == Some(id) => self.apply(flow),
            flow => self.waiting.push((id, flow)),
        }
    }

    fn forget_closed(&mut self) {
        let pages = &self.pages;
        self.waiting
            .retain(|(w, _)| pages.iter().any(|(id, _)| id == w));
    }

    fn exit(&mut self) -> Flow {
        if self.pages.last().is_some_and(|(_, p)| p.leaving()) {
            return Flow::Stay;
        }
        let bare = self.pages.last().is_some_and(|(_, p)| p.bare());
        let running = (0..self.pages.len()).any(|i| self.working(i));
        Flow::Push(Box::new(pages::leave::LeavePage::new(
            &self.ctx, bare, running,
        )))
    }

    fn apply(&mut self, flow: Flow) {
        match flow {
            Flow::Stay | Flow::Ignored => {}
            Flow::Push(page) => self.open(page),
            Flow::Replace(page) => {
                if self.pages.len() > 1 {
                    self.pages.pop();
                }
                self.forget_closed();
                self.open(page);
            }
            Flow::Pop => self.pop(1),
            Flow::PopN(n) => self.pop(n),
            Flow::Home => self.pop(self.pages.len().saturating_sub(1)),
            Flow::Quit => {
                for i in 0..self.pages.len() {
                    if self.working(i)
                        && let (Some(script), _) = self.pages[i].1.stop(&mut self.ctx)
                    {
                        script.stop();
                    }
                }
                self.quit = true;
            }
        }
    }

    fn pop(&mut self, n: usize) {
        for _ in 0..n {
            if self.pages.len() > 1 {
                self.pages.pop();
            }
        }
        self.forget_closed();
        if n > 0
            && let Some((id, page)) = self.pages.last_mut()
        {
            self.ctx.page = *id;
            // A flow queued while covered wins over `resumed`.
            let flow = match self.waiting.iter().position(|(w, _)| w == id) {
                Some(at) => self.waiting.remove(at).1,
                None => page.resumed(&mut self.ctx),
            };
            self.apply(flow);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        // Module, then the pages from the last root on. A run of questions is one place, not a
        // path.
        let from = self.pages.iter().rposition(|(_, p)| p.root()).unwrap_or(0);
        let mut path = vec![crate::i18n::t(&self.ctx.module.title)];
        path.extend(
            self.pages[from..]
                .iter()
                .filter(|(_, p)| !p.home())
                .map(|(_, p)| p.title())
                .filter(|t| !t.is_empty()),
        );
        // Note of the topmost page that has one, so a run's counter stays while it asks.
        let noted = self.pages.iter().rev().filter(|(id, _)| !self.over(*id));
        let note = noted.filter_map(|(_, p)| p.note(&self.ctx)).next();
        self.ctx.behind = (0..self.pages.len() - 1).any(|i| self.working(i));
        let over_menu = self.pages.len() > 1 && self.pages[self.pages.len() - 2].1.home();
        let (id, page) = self.pages.last_mut().expect("the dashboard stays");
        self.ctx.page = *id;
        self.ctx.cursor.set(None);
        if page.bare() {
            frame.buffer_mut().set_style(area, self.ctx.style.base());
            page.draw(area, frame.buffer_mut(), &mut self.ctx);
        } else {
            let content = draw::frame(area, frame.buffer_mut(), &self.ctx, &path, note);
            page.draw(content, frame.buffer_mut(), &mut self.ctx);
            let mut hints = page.hints(&self.ctx);
            // Back to the dashboard says so, as in the System Manager.
            if over_menu {
                for (_, does) in &mut hints {
                    if *does == Does::Back {
                        *does = Does::Menu;
                    }
                }
            }
            draw::footer(area, frame.buffer_mut(), &self.ctx, &hints);
        }
        // Terminal cursor at a drawn text box. Ratatui hides it otherwise.
        if let Some(at) = self.ctx.cursor.get() {
            frame.set_cursor_position(at);
        }
    }
}

/// However the program ends, no script it started runs on without it.
impl Drop for App {
    fn drop(&mut self) {
        if !self.quit {
            self.apply(Flow::Quit);
        }
    }
}
