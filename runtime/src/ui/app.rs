//! Page stack, shared context and the keys no page handles.

use ratatui::Frame;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use super::{Ctx, Data, Does, Flow, Key, Msg, Nav, Page, PageId, Style, draw, pages};
use crate::cli::Start;
use crate::store::Store;

pub struct App {
    pages: Vec<(PageId, Box<dyn Page>)>,
    next: PageId,
    /// Flow of a page that moved on while covered, applied once it is on top again.
    waiting: Vec<(PageId, Flow)>,
    pub ctx: Ctx,
    quit: bool,
    /// Wakes the status check to reread right after an action.
    poke: Option<Sender<()>>,
    /// Page and focus ids last written to the trace.
    traced: (String, Option<String>),
}

impl App {
    pub fn new(
        start: Start,
        dir: &std::path::Path,
        tx: Sender<Msg>,
        wake: Arc<dyn Fn() + Send + Sync>,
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
        let trace = match &start.trace {
            Some(path) => crate::trace::Trace::open(path)
                .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", path.display())))?,
            None => Default::default(),
        };
        let product = &crate::spec::loaded().product;
        let mut ctx = Ctx {
            module: start.module,
            store,
            style: Style::new(product, console),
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
            wake,
            page: 0,
            trace,
        };
        if settled {
            ctx.trace.line("language", &ctx.store.language);
        }
        let mut app = App {
            pages: Vec::new(),
            next: 0,
            waiting: Vec::new(),
            ctx,
            quit: false,
            poke: None,
            traced: Default::default(),
        };
        app.push(Box::new(pages::dashboard::DashboardPage::new()));
        if !settled && crate::i18n::langs().len() > 1 {
            app.push(Box::new(pages::language::LanguagePage::new()));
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
        let Some(status) = &crate::spec::loaded().product.status else {
            return;
        };
        let (poke, poked) = std::sync::mpsc::channel::<()>();
        self.poke = Some(poke);
        let (tx, wake, every, check) = (
            self.ctx.tx.clone(),
            self.ctx.wake.clone(),
            status.every,
            status.check.clone(),
        );
        let env = self.ctx.store.env();
        std::thread::spawn(move || {
            loop {
                let pass = crate::script::run(&check, &env).is_ok();
                if tx.send(Msg::Status(pass)).is_err() {
                    return;
                }
                wake();
                if poked.recv_timeout(every) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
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

    pub fn done(&self) -> bool {
        self.quit
    }

    /// Advances the top page without a person at the keyboard, or says why it needs one.
    pub fn unattended(&mut self) -> Result<(), String> {
        let (id, page) = self.pages.last_mut().expect("the dashboard stays");
        self.ctx.page = *id;
        let flow = page.unattended(&mut self.ctx)?;
        self.apply(flow);
        Ok(())
    }

    pub fn finished(&self) -> Option<Result<String, String>> {
        self.pages.last().and_then(|(_, p)| p.finished(&self.ctx))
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
                if self.pages.iter().any(|(_, p)| p.running()) {
                    crate::warn!("stopped by a signal");
                } else {
                    crate::info!("stopped by a signal");
                }
                self.apply(Flow::Quit);
            }
        }
        if let Some(by) = self.ctx.halt.take() {
            let mut scripts: Vec<crate::script::Session> = Vec::new();
            for (id, page) in self.pages.iter_mut().filter(|(id, _)| *id != by) {
                // What a run asked for before the stop is void, also between two scripts.
                if page.running() {
                    self.waiting.retain(|(w, _)| w != id);
                }
                scripts.extend(page.stop(&mut self.ctx));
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

    /// Hands a result to the page that asked. A covered page's flow waits until it is on top again.
    fn deliver(&mut self, id: PageId, f: impl FnOnce(&mut Box<dyn Page>, &mut Ctx) -> Flow) {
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
        if !(self.ctx.kiosk || self.ctx.module.leaves()) {
            return Flow::Quit;
        }
        if self.pages.last().is_some_and(|(_, p)| p.leaving()) {
            return Flow::Stay;
        }
        let bare = self.pages.last().is_some_and(|(_, p)| p.bare());
        let running = self.pages.iter().any(|(_, p)| p.running());
        Flow::Push(Box::new(pages::leave::LeavePage::new(
            &self.ctx, bare, running,
        )))
    }

    fn apply(&mut self, flow: Flow) {
        match flow {
            Flow::Stay | Flow::Ignored => {}
            Flow::Push(page) => self.push(page),
            Flow::Replace(page) => {
                if self.pages.len() > 1 {
                    self.pages.pop();
                }
                self.forget_closed();
                self.push(page);
            }
            Flow::Pop => self.pop(1),
            Flow::PopN(n) => self.pop(n),
            Flow::Home => self.pop(self.pages.len().saturating_sub(1)),
            Flow::Quit => {
                for (_, page) in &mut self.pages {
                    if let Some(script) = page.stop(&mut self.ctx) {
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
        let note = self.pages.iter().rev().find_map(|(_, p)| p.note(&self.ctx));
        self.ctx.behind = self.pages[..self.pages.len() - 1]
            .iter()
            .any(|(_, p)| p.running());
        let over_menu =
            self.pages.len() > 1 && self.pages[self.pages.len() - 2].1.id(&self.ctx) == "dashboard";
        let (id, page) = self.pages.last_mut().expect("the dashboard stays");
        self.ctx.page = *id;
        self.ctx.cursor.set(None);
        let traced = (page.id(&self.ctx), page.focus());
        if traced.0 != self.traced.0 {
            self.ctx.trace.line("page", &traced.0);
        }
        if let Some(focus) = &traced.1
            && traced != self.traced
        {
            self.ctx.trace.line("focus", focus);
        }
        self.traced = traced;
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

    /// Bottom page first.
    #[cfg(test)]
    pub fn titles(&self) -> Vec<String> {
        self.pages.iter().map(|(_, p)| p.title()).collect()
    }

    #[cfg(test)]
    pub fn depth(&self) -> usize {
        self.pages.len()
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ui::Key;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};

    /// App on the fixture product in its own temp dir, its scripts runnable.
    pub fn app(dry_run: bool) -> (App, Terminal<TestBackend>, Receiver<Msg>) {
        app_on(&crate::spec::tests::fixture(), dry_run)
    }

    /// App on the fixture with every occurrence of each text replaced.
    fn app_with(
        edits: &[(&str, &str)],
        dry_run: bool,
    ) -> (App, Terminal<TestBackend>, Receiver<Msg>) {
        let files: Vec<(&'static str, &'static [u8])> = crate::spec::tests::fixture()
            .into_iter()
            .map(|(path, body)| {
                let text = edits.iter().fold(
                    String::from_utf8_lossy(body).into_owned(),
                    |text, (from, to)| text.replace(from, to),
                );
                (path, &*Box::leak(text.into_bytes().into_boxed_slice()))
            })
            .collect();
        app_on(&files, dry_run)
    }

    /// App on the given product files, with the fixture's scripts.
    fn app_on(
        files: &[(&'static str, &'static [u8])],
        dry_run: bool,
    ) -> (App, Terminal<TestBackend>, Receiver<Msg>) {
        crate::script::tests::use_fixture();
        let (tx, rx) = std::sync::mpsc::channel();
        let loaded: &'static crate::spec::Loaded =
            Box::leak(Box::new(crate::spec::load(files).unwrap()));
        let module = loaded.module("setup").unwrap();
        let dir = std::env::temp_dir().join(format!("ui-test-{}", crate::script::tests::unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::new(module, &dir, dry_run);
        let ctx = Ctx {
            module,
            store,
            style: Style::new(&loaded.product, false),
            kiosk: false,
            status: None,
            offered: Default::default(),
            first: true,
            gated: true,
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
            wake: Arc::new(|| {}),
            page: 0,
            trace: Default::default(),
        };
        let mut app = App {
            pages: Vec::new(),
            next: 0,
            waiting: Vec::new(),
            ctx,
            quit: false,
            poke: None,
            traced: Default::default(),
        };
        app.push(Box::new(pages::dashboard::DashboardPage::new()));
        (app, Terminal::new(TestBackend::new(80, 30)).unwrap(), rx)
    }

    pub fn screen(app: &mut App, term: &mut Terminal<TestBackend>) -> String {
        term.draw(|f| app.draw(f)).unwrap();
        let buf = term.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn open(app: &mut App, page: Box<dyn Page>) {
        app.push(page);
    }

    pub fn press(app: &mut App, keys: &[Key]) {
        for k in keys {
            app.handle(Msg::Key(*k));
        }
    }

    pub fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle(Msg::Key(Key::Char(c)));
        }
    }

    /// Draws, ticks and handles background messages until they stop.
    pub fn settle(app: &mut App, term: &mut Terminal<TestBackend>, rx: &Receiver<Msg>) {
        let mut quiet = Instant::now();
        loop {
            term.draw(|f| app.draw(f)).unwrap();
            app.handle(Msg::Tick);
            match rx.recv_timeout(Duration::from_millis(30)) {
                Ok(msg) => {
                    app.handle(msg);
                    quiet = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) if quiet.elapsed() > Duration::from_millis(400) => {
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Pages and rows by id, never by their text, in the order they were on screen.
    #[test]
    fn the_trace_names_pages_and_rows_by_id() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(true);
        let path = app.ctx.store.path().with_extension("trace");
        app.ctx.trace = crate::trace::Trace::open(&path).unwrap();
        open(&mut app, Box::new(pages::language::LanguagePage::new()));
        press(&mut app, &[Key::Home]);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        type_text(&mut app, "de");
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down]);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        for _ in 0..2 {
            press(&mut app, &[Key::Enter]);
            settle(&mut app, &mut term, &rx);
        }
        let trace = std::fs::read_to_string(&path).unwrap();
        let mut lines = trace.lines();
        for want in [
            "page language",
            "focus en",
            "language en",
            "page question TUX_KEYMAP",
            "focus de",
            "page presets",
            "focus 1",
            "page question TUX_HOST",
            "page question TUX_DISK",
            "page dashboard",
            "focus start",
        ] {
            assert!(
                lines.any(|l| l == want),
                "{want} missing in order:\n{trace}"
            );
        }
    }

    /// Language page, first questions, profiles, open questions, dashboard.
    #[test]
    fn the_opening_asks_in_order_and_ends_on_the_dashboard() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(true);
        open(&mut app, Box::new(pages::language::LanguagePage::new()));
        let shown = screen(&mut app, &mut term);
        let langs = crate::i18n::langs();
        let names: Vec<&str> = langs.iter().map(|l| l.name.as_str()).collect();
        assert!(
            shown.contains("Please choose your language")
                && shown.contains("English")
                && names.iter().all(|n| shown.contains(n)),
            "{shown}"
        );
        // English is the first row, whatever the machine's locale.
        press(&mut app, &[Key::Home, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Keyboard") && shown.contains("us") && shown.contains("de"),
            "{shown}"
        );
        assert!(
            app.titles().last().unwrap() == "Keyboard" && shown.contains("Filter"),
            "asked first, its box open: {shown}"
        );
        type_text(&mut app, "de");
        press(&mut app, &[Key::Enter]);
        assert_eq!(app.ctx.store.get("TUX_KEYMAP"), "de");
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Profile")
                && shown.contains("Desktop")
                && shown.contains("Core")
                && shown.contains("A desktop."),
            "{shown}"
        );
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Hostname") && shown.contains("tuxbox") && shown.contains("1 of 2"),
            "prefilled and counted: {shown}"
        );
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Disk") && shown.contains("sda 20G") && shown.contains("2 of 2"),
            "{shown}"
        );
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.depth(), 1, "home: {:?}", app.titles());
        let shown = screen(&mut app, &mut term);
        for text in [
            "Install now",
            "Region",
            "Keyboard",
            "de",
            "System",
            "Hostname",
            "tuxbox",
            "Desktop",
            "—",
            "Storage",
            "sda",
            "Encryption",
            "Yes",
            "Interface language",
            "English",
            "Leave a note",
            "Reset all answers",
        ] {
            assert!(shown.contains(text), "{text} missing:\n{shown}");
        }
        assert!(
            !shown.contains("Virtual machine")
                && !shown.contains("Password")
                && !shown.contains("Driver"),
            "{shown}"
        );
        assert!(
            std::fs::read_to_string(app.ctx.store.path())
                .unwrap()
                .contains("TUX_HOST='tuxbox' # Hostname")
        );
    }

    fn answered(app: &mut App) {
        for (name, value) in [
            ("TUX_KEYMAP", "us"),
            ("TUX_HOST", "tuxbox"),
            ("TUX_DESKTOP", "none"),
            ("TUX_DISK", "sda"),
        ] {
            app.ctx.store.set(name, value);
        }
        app.ctx.first = false;
    }

    /// Back to the dashboard says so. A step back inside the page does not.
    #[test]
    fn back_to_the_dashboard_is_named_so() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(true);
        answered(&mut app);
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "host");
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("esc dashboard"), "{shown}");
        press(&mut app, &[Key::Esc]);
        let password = app.ctx.module.setting("TUX_PASSWORD").unwrap();
        let page = pages::password::PasswordPage::new(password, pages::Then::Pop);
        open(&mut app, Box::new(page));
        assert!(screen(&mut app, &mut term).contains("esc dashboard"));
        type_text(&mut app, "pw");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Repeat") && shown.contains("esc back"),
            "{shown}"
        );
    }

    #[test]
    fn the_dashboard_filters_and_opens_a_question_that_holds_an_answer_to_its_rule() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(true);
        answered(&mut app);
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "host");
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Hostname") && !shown.contains("Disk") && !shown.contains("Region"),
            "{shown}"
        );
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.titles().last().unwrap(), "Hostname");
        press(&mut app, &[Key::Ctrl('u')]);
        type_text(&mut app, "Tux");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Lower case letters, digits and - only."),
            "{shown}"
        );
        assert_eq!(app.ctx.store.get("TUX_HOST"), "tuxbox", "not taken");
        press(&mut app, &[Key::Ctrl('u')]);
        type_text(&mut app, "tux");
        press(&mut app, &[Key::Enter]);
        assert_eq!((app.ctx.store.get("TUX_HOST"), app.depth()), ("tux", 1));
        press(&mut app, &[Key::Esc]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("Disk"), "the filter is closed: {shown}");
    }

    /// Lists reread, password twice, module question, then the run: a mid-run question, confirm,
    /// closing text and the next rows.
    #[test]
    fn install_now_asks_the_password_confirms_and_runs_to_the_end() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(
            app.titles().last().unwrap(),
            "Password",
            "{:?}",
            app.titles()
        );
        type_text(&mut app, "pw");
        press(&mut app, &[Key::Enter]);
        assert!(screen(&mut app, &mut term).contains("Repeat"));
        type_text(&mut app, "px");
        press(&mut app, &[Key::Enter]);
        assert!(screen(&mut app, &mut term).contains("The two entries do not match."));
        type_text(&mut app, "pw");
        press(&mut app, &[Key::Enter]);
        type_text(&mut app, "pw");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Install on sda?") && shown.contains("Everything on it is erased."),
            "{shown}"
        );
        assert_eq!(app.ctx.store.get("TUX_PASSWORD"), "pw");
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Snapshot") && shown.contains("one") && shown.contains("two"),
            "asked mid-run: {shown}"
        );
        assert!(shown.contains("2 of 3"), "{shown}");
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("Put one in place?"), "{shown}");
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("› Setup › Done")
                && shown.contains("Set up")
                && shown.contains("tuxbox boots.")
                && shown.contains("Took 00:0")
                && shown.contains("1 of 1 tests passed"),
            "{shown}"
        );
        assert_eq!(shown.matches("Done").count(), 1, "{shown}");
        assert!(
            shown.contains("Open a shell") && shown.contains("Continue"),
            "{shown}"
        );
        assert_eq!(app.ctx.store.get("TUX_PASSWORD"), "", "forgotten");
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        assert_eq!(
            std::fs::read_to_string(dir.join("host")).unwrap().trim(),
            "tuxbox"
        );
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Restart") && shown.contains("Exit"),
            "{shown}"
        );
    }

    /// Blank rows under the start and the answers, each action under its group heading, the
    /// language first under the heading the module names.
    #[test]
    fn the_dashboard_keeps_the_modules_order() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        let shown = screen(&mut app, &mut term);
        let rows: Vec<&str> = shown
            .lines()
            .map(|l| l.trim_start_matches([' ', '▶']).trim_end())
            .skip_while(|l| !l.starts_with("Install now"))
            .collect();
        let at = |label: &str| {
            rows.iter()
                .position(|r| r.starts_with(label))
                .unwrap_or_else(|| panic!("{label} missing:\n{shown}"))
        };
        let order = [
            at("Install now"),
            at("Extras"),
            at("Leave a note"),
            at("Region"),
            at("Interface language"),
            at("Keyboard"),
            at("Reset all answers"),
        ];
        assert!(order.is_sorted(), "{order:?}\n{shown}");
        assert_eq!(rows[order[0] + 1], "", "no gap under the start:\n{shown}");
        assert_eq!(
            order[2],
            order[1] + 1,
            "the action is not under its heading:\n{shown}"
        );
        assert_eq!(rows[order[6] - 1], "", "no gap under the answers:\n{shown}");
        assert_eq!(
            [order[4], order[5]],
            [order[3] + 1, order[3] + 2],
            "the language is not first under its heading:\n{shown}"
        );
    }

    /// Held movement and typing repeat, a held enter does not. Paste types into a text box and does
    /// nothing elsewhere.
    #[test]
    fn held_keys_and_pasted_text_go_only_where_they_belong() {
        assert!(!Key::Enter.repeats(true) && !Key::Esc.repeats(true) && !Key::Tab.repeats(true));
        assert!(Key::Backspace.repeats(true) && Key::Char('a').repeats(true));
        assert!(!Key::Char('a').repeats(false) && Key::Down.repeats(false));
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        app.handle(Msg::Held(Key::Enter));
        assert_eq!(app.depth(), 1, "a held enter opened {:?}", app.titles());
        app.handle(Msg::Paste("fq".into()));
        let shown = screen(&mut app, &mut term);
        assert!(!app.done() && !shown.contains("Filter"), "{shown}");
        press(&mut app, &[Key::Char('f')]);
        app.handle(Msg::Paste("host\n".into()));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Hostname") && !shown.contains("Disk"),
            "{shown}"
        );
    }

    /// Actions of the last answers' group follow them, with a blank row instead of a heading.
    #[test]
    fn actions_under_answers_of_their_group_repeat_no_heading() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app_with(
            &[
                (
                    "dashboard: [start, note, settings, reset, net]",
                    "dashboard: [start, settings, note, net, reset]",
                ),
                ("group: Extras\n", "group: Storage\n"),
                ("group: Network\n", "group: Storage\n"),
            ],
            false,
        );
        answered(&mut app);
        app.ctx.offered.insert("net".into(), true);
        let shown = screen(&mut app, &mut term);
        let rows: Vec<&str> = shown
            .lines()
            .map(|l| l.trim_start_matches([' ', '▶']).trim_end())
            .collect();
        let at = |label: &str| {
            rows.iter()
                .position(|r| r.starts_with(label))
                .unwrap_or_else(|| panic!("{label} missing:\n{shown}"))
        };
        let last = at("Encryption");
        assert_eq!(rows[last + 1], "", "{shown}");
        assert_eq!(
            [at("Leave a note"), at("Join a network")],
            [last + 2, last + 3],
            "{shown}"
        );
        assert_eq!(shown.matches("Storage").count(), 1, "{shown}");
        assert!(
            !shown.contains("Extras") && !shown.contains("Network"),
            "{shown}"
        );
    }

    #[test]
    fn a_group_without_a_row_has_no_heading() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        app.ctx.offered.insert("net".into(), false);
        let shown = screen(&mut app, &mut term);
        assert!(
            !shown.contains("Network") && !shown.contains("Join a network"),
            "{shown}"
        );
        app.ctx.offered.insert("net".into(), true);
        let shown = screen(&mut app, &mut term);
        let rows: Vec<&str> = shown.lines().map(|l| l.trim_matches([' ', '▶'])).collect();
        let at = rows.iter().position(|r| *r == "Join a network");
        assert_eq!(at.map(|at| rows[at - 1]), Some("Network"), "{shown}");
    }

    /// Placeholder: a question's title, a password's title, then the repeat prompt.
    #[test]
    fn an_empty_box_names_what_goes_in_it() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(true);
        answered(&mut app);
        let boxed =
            |shown: &str, hint: &str| shown.lines().any(|l| l.trim() == format!("› {hint}"));
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "host");
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Ctrl('u')]);
        let shown = screen(&mut app, &mut term);
        assert!(boxed(&shown, "Hostname"), "{shown}");
        let password = app.ctx.module.setting("TUX_PASSWORD").unwrap();
        open(
            &mut app,
            Box::new(pages::password::PasswordPage::new(
                password,
                pages::Then::Pop,
            )),
        );
        let shown = screen(&mut app, &mut term);
        assert!(boxed(&shown, "Password"), "{shown}");
        type_text(&mut app, "pw");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(boxed(&shown, "Repeat"), "{shown}");
    }

    /// A finished line once, a redrawn line in its current state, a long line wrapped.
    #[test]
    fn tab_shows_what_the_running_tasks_print_and_turns_back() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        let id = app.next;
        let print = |app: &mut App, e| app.handle(Msg::Run(id, e));
        print(&mut app, crate::script::Event::Line("first".into()));
        print(&mut app, crate::script::Event::Drawn("50%".into()));
        press(&mut app, &[Key::Tab]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Running")
                && shown.contains("first")
                && shown.contains("50%")
                && shown.contains("tab compact"),
            "{shown}"
        );
        assert!(!shown.contains("Prepare the disk"), "{shown}");
        print(&mut app, crate::script::Event::Drawn("75%".into()));
        print(&mut app, crate::script::Event::Line("100%".into()));
        let long = format!("{}omega", "word ".repeat(30));
        print(&mut app, crate::script::Event::Line(long));
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("100%") && shown.contains("omega"), "{shown}");
        assert!(!shown.contains("50%") && !shown.contains("75%"), "{shown}");
        press(&mut app, &[Key::Tab]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Prepare the disk") && shown.contains("tab details"),
            "{shown}"
        );
        assert!(!shown.contains("first"), "{shown}");
    }

    /// The row above the command box, then the box from its top to its bottom, each trimmed.
    fn command_box(shown: &str) -> (&str, Vec<&str>) {
        let rows: Vec<&str> = shown.lines().map(str::trim).collect();
        let top = rows.iter().position(|r| r.starts_with('╭'));
        let top = top.unwrap_or_else(|| panic!("no box:\n{shown}"));
        let height = rows[top..].iter().position(|r| r.starts_with('╰'));
        let height = height.unwrap_or_else(|| panic!("no bottom:\n{shown}"));
        let title = rows[top]
            .strip_prefix("╭─ ")
            .and_then(|r| r.split(" ─").next())
            .unwrap_or_else(|| panic!("no title:\n{shown}"));
        (title, rows[top..=top + height].to_vec())
    }

    /// The list names no command. Tab boxes the running one with its task's title in the border.
    /// The script keeps the confirmed ones after a head that asks what the run asked, never a
    /// password itself.
    #[test]
    fn tab_boxes_the_running_command_and_the_script_keeps_the_confirmed_ones() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "requires: [root]\ndashboard",
                "script: script_head()\nrequires: [root]\ndashboard",
            )],
            false,
        );
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        app.ctx.store.set("TUX_PASSWORD", "secret-word");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Prepare the disk") && !shown.contains("sleep"),
            "{shown}"
        );
        press(&mut app, &[Key::Tab]);
        let shown = screen(&mut app, &mut term);
        let (title, rows) = command_box(&shown);
        assert_eq!(title, "Prepare the disk", "{shown}");
        assert!(
            rows.len() == 3
                && rows[0].ends_with('╮')
                && rows[1].starts_with("│ sleep 30 ")
                && rows[1].ends_with('│'),
            "{shown}"
        );
        assert!(
            !shown.contains("echo sda") && shown.matches("Prepare the disk").count() == 1,
            "{shown}"
        );
        let script = std::fs::read_to_string(app.ctx.store.script()).unwrap();
        for part in [
            "#!/usr/bin/env bash\n",
            "\nloadkeys us\n",
            "\npassword TUX_PASSWORD 'Password'\n",
            "\necho 'Install on sda?'\n",
            "─ Prepare the disk ─",
            "\necho sda\n",
        ] {
            assert!(script.contains(part), "{part:?} missing:\n{script}");
        }
        assert!(
            !script.contains("sleep 30") && !script.contains("secret-word"),
            "{script}"
        );
        app.handle(Msg::Stop);
        settle(&mut app, &mut term, &rx);
    }

    /// A new command replaces the box and the output under it. A long one wraps whole within the
    /// box, also at 40 columns with a cut title. A longer one ends in an ellipsis and leaves the
    /// output its rows.
    #[test]
    fn a_new_command_replaces_the_box_and_its_output() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let title = "Rank the mirrors and refresh the keyring";
        let (mut app, mut term, rx) = app_with(
            &[
                (
                    "requires: [root]\ndashboard",
                    "script: script_head()\nrequires: [root]\ndashboard",
                ),
                ("title: Prepare the disk", &format!("title: {title}")),
            ],
            false,
        );
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        let id = app.next;
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Tab]);
        let print = |app: &mut App, e| app.handle(Msg::Run(id, e));
        print(&mut app, crate::script::Event::Line("table written".into()));
        assert!(screen(&mut app, &mut term).contains("table written"));
        print(
            &mut app,
            crate::script::Event::Command("mkfs.btrfs -f /dev/sda2".into()),
        );
        let shown = screen(&mut app, &mut term);
        assert!(
            command_box(&shown).1[1].starts_with("│ mkfs.btrfs -f /dev/sda2 "),
            "{shown}"
        );
        assert!(
            !shown.contains("sleep 30") && !shown.contains("table written"),
            "{shown}"
        );

        let packages: Vec<String> = (1..=12).map(|n| format!("package-{n:02}")).collect();
        let long = format!("pacstrap -K /mnt {}", packages.join(" "));
        print(&mut app, crate::script::Event::Command(long.clone()));
        let mut narrow = Terminal::new(TestBackend::new(40, 30)).unwrap();
        for (term, cut) in [(&mut term, false), (&mut narrow, true)] {
            let shown = screen(&mut app, term);
            let (above, rows) = command_box(&shown);
            if cut {
                let kept = above.strip_suffix('…').unwrap_or_else(|| panic!("{shown}"));
                assert!(title.starts_with(kept), "{shown}");
            } else {
                assert_eq!(above, title, "{shown}");
            }
            let w = crate::ui::draw::width(rows[0]);
            assert!(
                rows.iter().all(|r| crate::ui::draw::width(r) == w),
                "{shown}"
            );
            let inner = &rows[1..rows.len() - 1];
            assert!(
                inner.len() > 1
                    && inner
                        .iter()
                        .all(|r| r.starts_with("│ ") && r.ends_with('│')),
                "{shown}"
            );
            let text: Vec<&str> = inner.iter().map(|r| r.trim_matches('│').trim()).collect();
            assert_eq!(text.join(" "), long, "{shown}");
        }

        let lines: Vec<String> = (1..=100).map(|n| format!("line {n}")).collect();
        let heredoc = format!("cat >/etc/big <<'EOF'\n{}\nEOF", lines.join("\n"));
        print(&mut app, crate::script::Event::Command(heredoc));
        print(&mut app, crate::script::Event::Line("written".into()));
        let shown = screen(&mut app, &mut term);
        let (_, rows) = command_box(&shown);
        let last = rows[rows.len() - 2].trim_matches('│').trim();
        assert!(
            last.ends_with('…') && !shown.contains("line 100"),
            "{shown}"
        );
        let all: Vec<&str> = shown.lines().map(str::trim).collect();
        let bottom = all.iter().position(|r| r.starts_with('╰')).unwrap();
        assert_eq!(all[bottom + 1..bottom + 3], ["", "written"], "{shown}");
        app.handle(Msg::Stop);
        settle(&mut app, &mut term, &rx);
    }

    /// A test records nothing, so while it runs its output stands under the title alone.
    #[test]
    fn a_running_test_shows_no_command() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "requires: [root]\ndashboard",
                "script: script_head()\nrequires: [root]\ndashboard",
            )],
            false,
        );
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "checked");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Tab]);
        let shown = screen(&mut app, &mut term);
        let rows: Vec<&str> = shown.lines().map(str::trim).collect();
        assert!(
            rows.windows(3)
                .any(|w| w == ["Prepare the disk", "", "checking"]),
            "{shown}"
        );
        assert!(
            !shown.contains('╭') && !shown.contains("echo sda"),
            "{shown}"
        );
        app.handle(Msg::Stop);
        settle(&mut app, &mut term, &rx);
    }

    /// A `script` function that fails ends the run before its first task: no command of a task
    /// shows, and no script is written.
    #[test]
    fn a_failing_script_function_ends_the_run_before_its_first_task() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "requires: [root]\ndashboard",
                "script: broken()\nrequires: [root]\ndashboard",
            )],
            false,
        );
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Nothing after it ran.") && !shown.contains("echo sda"),
            "{shown}"
        );
        assert!(!app.ctx.store.script().exists());
    }

    /// A dry run changes nothing, so it writes no script either.
    #[test]
    fn a_dry_run_writes_no_script() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "requires: [root]\ndashboard",
                "script: script_head()\nrequires: [root]\ndashboard",
            )],
            true,
        );
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        assert!(!app.ctx.store.script().exists());
    }

    #[test]
    fn the_command_box_fits_any_size() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        let id = app.next;
        screen(&mut app, &mut term);
        app.handle(Msg::Tick);
        press(&mut app, &[Key::Tab]);
        let command = format!("pacstrap -K /mnt {}", "package ".repeat(40));
        app.handle(Msg::Run(id, crate::script::Event::Command(command)));
        app.handle(Msg::Run(id, crate::script::Event::Line("50%".into())));
        for (w, h) in [
            (80, 12),
            (80, 7),
            (80, 6),
            (120, 2),
            (120, 1),
            (12, 30),
            (5, 30),
            (4, 30),
        ] {
            screen(
                &mut app,
                &mut Terminal::new(TestBackend::new(w, h)).unwrap(),
            );
        }
    }

    /// Outcome and duration stand in the header.
    #[test]
    fn a_run_without_a_report_ends_on_its_outcome_and_its_time() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[("report: |\n  Set up\n\n  {{TUX_HOST}} boots.\n", "")],
            false,
        );
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("› Setup › Done")
                && shown.contains("Took 00:0")
                && shown.contains("Continue"),
            "{shown}"
        );
        assert!(!shown.contains("boots."), "{shown}");
    }

    /// Stopping the run on leave does not stop the leave action itself.
    #[test]
    fn a_way_out_carries_out_its_action() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let leave = Box::new(pages::leave::LeavePage::new(&app.ctx, false, false));
        open(&mut app, leave);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        assert!(
            app.done() && dir.join("restarted").exists(),
            "Restart did not run to its end:\n{shown}"
        );
    }

    /// The run starts behind the leave page. Its question waits until the leave page closes.
    #[test]
    fn the_run_goes_on_behind_the_way_out_and_what_it_asks_waits() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Esc]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert_eq!(app.titles().last().unwrap(), "Leave", "{shown}");
        assert!(shown.contains("2 of 3"), "the run stood still:\n{shown}");
        press(&mut app, &[Key::Esc]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert_eq!(app.titles().last().unwrap(), "Snapshot", "{shown}");
        assert!(shown.contains("one") && shown.contains("two"), "{shown}");
    }

    #[test]
    fn the_way_out_warns_of_a_run_only_while_it_goes_on() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "    asks:\n      name: TUX_SNAPSHOT\n      title: Snapshot\n      options: options_snapshots()\n    confirm: |\n      Put {{TUX_SNAPSHOT}} in place?\n",
                "",
            )],
            false,
        );
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Esc]);
        let warning = "The run continues in the background.";
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains(warning), "{shown}");
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(!shown.contains(warning), "the run is over:\n{shown}");
        press(&mut app, &[Key::Esc]);
        assert!(screen(&mut app, &mut term).contains("› Setup › Done"));
    }

    /// The task gets a stop request and may clean up. The leave action runs once it has ended.
    #[test]
    fn a_way_out_stops_the_run_gently_before_its_action() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Esc]);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Down, Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("› Setup › Leave"), "{shown}");
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        assert!(
            app.done() && dir.join("restarted").exists(),
            "Restart did not run to its end:\n{shown}"
        );
        assert!(
            dir.join("stopped").exists(),
            "the task was not asked to end"
        );
    }

    /// Also where the way out then fails and the page closes over the stopped run.
    #[test]
    fn a_run_stopped_for_a_way_out_asks_nothing_more() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(&[("run: restart()", "run: broken()")], false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Esc]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.titles().last().unwrap(), "Leave");
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Exit code") && !shown.contains("Back to the run"),
            "{shown}"
        );
        press(&mut app, &[Key::Esc]);
        settle(&mut app, &mut term, &rx);
        assert_ne!(app.titles().last().unwrap(), "Snapshot");
    }

    /// What a requirement said may rest on the state the status watches, such as a cable.
    #[test]
    fn a_status_that_turns_asks_the_requirements_again() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[
                ("run: is_root()", "run: join()"),
                ("requires: [is_root()]", "requires: [join()]"),
            ],
            false,
        );
        app.ctx.offered.insert("net".into(), false);
        app.handle(Msg::Status(false));
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.ctx.offered.get("net"), Some(&false));
        app.handle(Msg::Status(true));
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.ctx.offered.get("net"), Some(&true));
    }

    /// Whatever the answer in between: the list just read is what counts.
    #[test]
    fn a_value_its_list_offers_again_is_taken() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.unoffer("TUX_DISK");
        app.ctx.store.set("TUX_DISK", "sdq");
        let disk = app.ctx.module.setting("TUX_DISK").unwrap();
        let page = pages::question::QuestionPage::setting(disk, pages::Then::Pop);
        open(&mut app, Box::new(page));
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Char('g'), Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert_eq!(app.ctx.store.get("TUX_DISK"), "sda", "{shown}");
    }

    /// The footer names what enter does on the row under the cursor.
    #[test]
    fn enter_is_named_after_the_row_it_is_on() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("⏎ continue"), "{shown}");
        press(&mut app, &[Key::Up]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("⏎ run"), "{shown}");
    }

    /// Tab keeps the last task after the run. Row keys do nothing while it hides the rows.
    #[test]
    fn tab_keeps_the_last_task_after_the_run() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Continue") && shown.contains("tab details"),
            "{shown}"
        );
        press(&mut app, &[Key::Tab]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Took 00:0")
                && shown.contains("Install the base")
                && shown.contains("tab compact"),
            "{shown}"
        );
        assert!(
            !shown.contains("Continue") && !shown.contains("Go back to a snapshot"),
            "{shown}"
        );
        press(&mut app, &[Key::Enter]);
        assert!(!app.done(), "an enter over the text chose a row");
        press(&mut app, &[Key::Tab]);
        assert!(screen(&mut app, &mut term).contains("Continue"));
    }

    /// Back acts as the last row: after success the leave page, after failure the question before
    /// the dashboard. Never the password page, still behind the run.
    #[test]
    fn back_from_an_ended_run_leads_on_and_never_to_the_questions_behind_it() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        for (host, expect) in [("tuxbox", "Restart"), ("broken", "Back to the dashboard?")] {
            let (mut app, mut term, rx) = app(false);
            answered(&mut app);
            app.ctx.store.set("TUX_HOST", host);
            screen(&mut app, &mut term);
            press(&mut app, &[Key::Enter]);
            settle(&mut app, &mut term, &rx);
            assert_eq!(
                app.titles().last().unwrap(),
                "Password",
                "{:?}",
                app.titles()
            );
            for _ in 0..2 {
                type_text(&mut app, "pw");
                press(&mut app, &[Key::Enter]);
            }
            press(&mut app, &[Key::Down, Key::Enter]);
            settle(&mut app, &mut term, &rx);
            press(&mut app, &[Key::Enter]);
            settle(&mut app, &mut term, &rx);
            press(&mut app, &[Key::Down, Key::Enter]);
            settle(&mut app, &mut term, &rx);
            if host == "tuxbox" {
                press(&mut app, &[Key::Enter]);
                settle(&mut app, &mut term, &rx);
            }
            std::thread::sleep(Duration::from_millis(650));
            let shown = screen(&mut app, &mut term);
            assert!(shown.contains("› Setup › "), "{host}: {shown}");
            press(&mut app, &[Key::Esc]);
            let shown = screen(&mut app, &mut term);
            assert!(shown.contains(expect), "{host}: {shown}");
            assert_ne!(app.titles().last().unwrap(), "Password", "{host}");
        }
    }

    /// The next start asks for them again, and none stays in memory.
    #[test]
    fn backing_out_of_a_password_forgets_the_ones_typed_before_it() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "  Storage:\n",
                "    - name: TUX_DISK_PASSWORD\n      type: new-password\n      title: Disk password\n  Storage:\n",
            )],
            false,
        );
        answered(&mut app);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(
            app.titles().last().unwrap(),
            "Password",
            "{:?}",
            app.titles()
        );
        for _ in 0..2 {
            type_text(&mut app, "pw");
            press(&mut app, &[Key::Enter]);
        }
        assert_eq!(
            app.titles().last().unwrap(),
            "Disk password",
            "{:?}",
            app.titles()
        );
        assert_eq!(app.ctx.store.get("TUX_PASSWORD"), "pw");
        press(&mut app, &[Key::Esc]);
        assert_eq!(
            app.titles().last().unwrap(),
            "Password",
            "{:?}",
            app.titles()
        );
        assert_eq!(
            app.ctx.store.get("TUX_PASSWORD"),
            "",
            "forgotten on the way back"
        );
        press(&mut app, &[Key::Esc]);
        assert_eq!(app.depth(), 1, "{:?}", app.titles());
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.titles().last().unwrap(), "Password", "asked again");
    }

    #[test]
    fn a_task_that_stops_itself_is_told_in_the_modules_words_and_a_broken_one_in_full() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        for (host, expect) in [
            ("taken", "taken is on the network already."),
            ("broken", "Install the base"),
        ] {
            let (mut app, mut term, rx) = app(false);
            answered(&mut app);
            app.ctx.store.set("TUX_HOST", host);
            app.ctx.store.set("TUX_DESKTOP", "gnome");
            app.ctx.store.set("TUX_DRIVER", "none");
            let run = Box::new(pages::run::RunPage::new(&app.ctx));
            open(&mut app, run);
            settle(&mut app, &mut term, &rx);
            press(&mut app, &[Key::Enter]);
            settle(&mut app, &mut term, &rx);
            press(&mut app, &[Key::Down, Key::Enter]);
            settle(&mut app, &mut term, &rx);
            std::thread::sleep(Duration::from_millis(650));
            let shown = screen(&mut app, &mut term);
            assert!(shown.contains(expect), "{host}: {shown}");
            assert!(shown.contains("› Setup › Failed"), "{host}: {shown}");
            assert_eq!(shown.matches("Failed").count(), 1, "{host}: {shown}");
            if host == "broken" {
                assert!(
                    shown.contains("Stopped at Install the base")
                        && shown.contains("Nothing after it ran.")
                        && shown.contains("Exit code")
                        && shown.contains("Back to the dashboard"),
                    "{shown}"
                );
                assert!(shown.contains("task.sh:2"), "{shown}");
            }
        }
    }

    #[test]
    fn an_optional_task_that_fails_is_counted_and_read_behind_the_results() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.set("TUX_DESKTOP", "gnome");
        app.ctx.store.set("TUX_DRIVER", "none");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("1 of 1 optional tasks failed") && shown.contains("Test results"),
            "{shown}"
        );
        press(&mut app, &[Key::Up, Key::Up, Key::Up, Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("Install the desktop"), "{shown}");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Exit code") && shown.contains("task.sh:1"),
            "{shown}"
        );
    }

    #[test]
    fn an_optional_task_that_stops_itself_is_told_in_the_modules_words() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "    title: Install the base\n",
                "    title: Install the base\n    allow-failure: true\n",
            )],
            false,
        );
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "taken");
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        screen(&mut app, &mut term);
        press(
            &mut app,
            &[Key::Up, Key::Up, Key::Up, Key::Enter, Key::Enter],
        );
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("The name is taken"), "{shown}");
    }

    /// The task fails with why, instead of being skipped as if there were nothing to choose.
    #[test]
    fn a_list_a_task_cannot_read_fails_it() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[("options: options_snapshots()", "options: broken()")],
            false,
        );
        answered(&mut app);
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("› Failed") && shown.contains("Go back to a snapshot"),
            "{shown}"
        );
    }

    /// From the module's options and from a command's lines without a label of their own.
    #[test]
    fn a_list_names_none_in_words() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) =
            app_with(&[("options: options_disks()", "options: note()")], false);
        answered(&mut app);
        app.ctx.store.set("TUX_NOTE", "none");
        for name in ["TUX_DESKTOP", "TUX_DISK"] {
            let s = app.ctx.module.setting(name).unwrap();
            open(
                &mut app,
                Box::new(pages::question::QuestionPage::setting(s, pages::Then::Pop)),
            );
            screen(&mut app, &mut term);
            settle(&mut app, &mut term, &rx);
            let shown = screen(&mut app, &mut term);
            let rows: Vec<&str> = shown
                .lines()
                .map(|l| l.trim_start_matches(['▶', ' ']))
                .collect();
            assert!(
                rows.contains(&"None") && !rows.contains(&"none"),
                "{name}: {shown}"
            );
            press(&mut app, &[Key::Esc]);
        }
    }

    #[test]
    fn alt_backspace_deletes_a_word_in_a_text_box() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let s = app.ctx.module.setting("TUX_HOST").unwrap();
        open(
            &mut app,
            Box::new(pages::question::QuestionPage::setting(s, pages::Then::Pop)),
        );
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Ctrl('u')]);
        type_text(&mut app, "tux-box");
        press(&mut app, &[Key::AltBackspace]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("tux-") && !shown.contains("tux-box"),
            "{shown}"
        );
    }

    /// Instead of a text box that looks intended.
    #[test]
    fn a_list_a_setting_cannot_read_says_why() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) =
            app_with(&[("options: options_disks()", "options: broken()")], false);
        answered(&mut app);
        let s = app.ctx.module.setting("TUX_DISK").unwrap();
        open(
            &mut app,
            Box::new(pages::question::QuestionPage::setting(s, pages::Then::Pop)),
        );
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("exit 1"), "{shown}");
    }

    /// Esc takes the requirement's page away, not the requirement.
    #[test]
    fn a_refused_requirement_holds_the_work_back() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(&[("run: is_root()", "run: broken()")], false);
        answered(&mut app);
        app.ctx.gated = false;
        open(&mut app, Box::new(pages::splash::SplashPage::new()));
        press(&mut app, &[Key::Char('x')]);
        settle(&mut app, &mut term, &rx);
        let refused = "This has to run as root.";
        assert!(screen(&mut app, &mut term).contains(refused));
        press(&mut app, &[Key::Esc]);
        assert_eq!(app.depth(), 1, "{:?}", app.titles());
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains(refused) && !app.ctx.gated, "{shown}");
    }

    /// Not back to the dashboard, where the work would have to be started again.
    #[test]
    fn a_requirement_that_passes_at_the_start_leads_on_to_the_work() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(&[("run: is_root()", "run: join()")], false);
        answered(&mut app);
        app.ctx.gated = false;
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert!(app.ctx.gated);
        assert_eq!(
            app.titles().last().unwrap(),
            "Password",
            "{:?}",
            app.titles()
        );
    }

    /// Nothing runs behind a report.
    #[test]
    fn leaving_over_a_report_warns_of_no_run() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        open(
            &mut app,
            Box::new(pages::report::ReportPage::new(
                "report update".into(),
                "Update".into(),
                "Up to date".into(),
                false,
                pages::report::Close::PopN(1),
            )),
        );
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Char('q')]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("› Leave") && !shown.contains("The run continues in the background."),
            "{shown}"
        );
    }

    /// A row after the run, its description longer than the screen is wide.
    #[test]
    fn a_description_reads_whole_on_a_narrow_screen() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, _, rx) = app_with(
            &[(
                "description: Until exit.",
                "description: Opens a shell in the system on the disk. Type exit to leave, the system stays mounted.",
            )],
            false,
        );
        answered(&mut app);
        let mut term = Terminal::new(TestBackend::new(40, 30)).unwrap();
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Down, Key::Enter]);
        settle(&mut app, &mut term, &rx);
        std::thread::sleep(Duration::from_millis(650));
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Up]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("stays mounted."), "{shown}");
    }

    /// The rule an answer breaks reads whole on a narrow screen.
    #[test]
    fn an_error_reads_whole_on_a_narrow_screen() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, _, rx) = app_with(
            &[(
                "error: Lower case letters, digits and - only.",
                "error: Up to 32 lower case letters, digits or -, starting with a letter, never ending with -.",
            )],
            true,
        );
        answered(&mut app);
        let mut term = Terminal::new(TestBackend::new(40, 30)).unwrap();
        let s = app.ctx.module.setting("TUX_HOST").unwrap();
        open(
            &mut app,
            Box::new(pages::question::QuestionPage::setting(s, pages::Then::Pop)),
        );
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Ctrl('u')]);
        type_text(&mut app, "Tux");
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("ending with -."), "{shown}");
    }

    /// A stop signal stops the task gently, then the program ends.
    #[test]
    fn a_stop_signal_ends_the_run_and_the_program() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        app.handle(Msg::Stop);
        assert!(app.done(), "the program goes on");
        assert!(
            dir.join("stopped").exists(),
            "the task was not asked to end"
        );
    }

    /// Enter alone stops nothing.
    #[test]
    fn leaving_a_run_opens_on_the_way_back_to_it() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Esc]);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("› Leave") && shown.contains("Back to the run"),
            "{shown}"
        );
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(
            !shown.contains("› Leave") && !app.done() && !dir.join("stopped").exists(),
            "{shown}"
        );
    }

    /// Backspace deletes in a filter, esc closes it.
    #[test]
    fn backspace_in_an_empty_filter_only_deletes() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Char('f'), Key::Char('x')]);
        press(&mut app, &[Key::Backspace, Key::Backspace, Key::Backspace]);
        screen(&mut app, &mut term);
        assert!(app.pages.last().unwrap().1.typing(), "the filter closed");
        assert_eq!(app.depth(), 1, "{:?}", app.titles());
        press(&mut app, &[Key::Esc]);
        assert!(!app.pages.last().unwrap().1.typing(), "esc left it open");
    }

    /// However the program ends, no task it started runs on.
    #[test]
    fn a_task_ends_with_the_program() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        app.ctx.store.set("TUX_HOST", "slow");
        let dir = app.ctx.store.path().parent().unwrap().to_path_buf();
        let run = Box::new(pages::run::RunPage::new(&app.ctx));
        open(&mut app, run);
        screen(&mut app, &mut term);
        settle(&mut app, &mut term, &rx);
        drop(app);
        assert!(
            dir.join("stopped").exists(),
            "the task outlived the program"
        );
    }

    #[test]
    fn an_action_asks_its_input_runs_and_reports() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "note");
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        assert_eq!(app.titles().last().unwrap(), "Note");
        type_text(&mut app, "hi");
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Noted") && shown.contains("hi is written down."),
            "{shown}"
        );
        press(&mut app, &[Key::Enter]);
        assert_eq!(app.depth(), 1);
    }

    /// Asked at that moment: what the dashboard last saw may be older than a cable plugged in.
    #[test]
    fn a_failed_action_asks_its_fallbacks_requirements_anew() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[
                ("run: is_root()", "run: join()"),
                ("requires: [is_root()]", "requires: [join()]"),
                (
                    "    run: note()\n",
                    "    run: broken()\n    on:\n      failure: [net]\n",
                ),
            ],
            false,
        );
        answered(&mut app);
        app.ctx.offered.insert("net".into(), false);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "note");
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        type_text(&mut app, "hi");
        press(&mut app, &[Key::Enter]);
        settle(&mut app, &mut term, &rx);
        let shown = screen(&mut app, &mut term);
        assert_eq!(app.depth(), 1, "the fallback did not run:\n{shown}");
    }

    /// The leave page on a bare first page is bare too, and esc has nothing to go back to.
    #[test]
    fn leaving_from_the_first_page_stays_bare() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _) = app(true);
        open(&mut app, Box::new(pages::language::LanguagePage::new()));
        press(&mut app, &[Key::Esc]);
        assert_eq!(
            app.titles().last().unwrap(),
            "",
            "esc stays on the first page"
        );
        press(&mut app, &[Key::Char('q')]);
        assert_eq!(app.titles().last().unwrap(), "Leave");
        let shown = screen(&mut app, &mut term);
        assert!(
            shown.contains("Restart")
                && shown.contains("Exit")
                && shown.contains("choose")
                && !shown.contains('\u{203a}'),
            "{shown}"
        );
        press(&mut app, &[Key::Esc]);
        assert_eq!(app.titles().last().unwrap(), "");
    }

    /// The program on the real product, started beside the answer file given.
    fn started(conf: Option<&str>) -> App {
        let module = crate::spec::loaded().modules.first().unwrap();
        let dir = std::env::temp_dir().join(format!("app-new-{}", crate::script::tests::unique()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(conf) = conf {
            std::fs::write(dir.join(format!("{}.conf", module.id)), conf).unwrap();
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let start = Start {
            module,
            dry_run: true,
            kiosk: false,
            unattended: false,
            trace: None,
        };
        App::new(start, &dir, tx, Arc::new(|| {}), false).unwrap()
    }

    #[test]
    fn a_kept_language_skips_the_first_page() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let depth = |conf: Option<&str>| started(conf).depth();
        let asked = if crate::i18n::langs().len() > 1 { 3 } else { 2 };
        assert_eq!(
            depth(None),
            asked,
            "the dashboard, the first page, the wordmark"
        );
        assert_eq!(
            depth(Some("MODULE_LANGUAGE='en'\n")),
            2,
            "the dashboard and the wordmark"
        );
    }

    /// Choosing the language writes the file already, with the profiles still to come.
    #[test]
    fn a_file_without_an_answer_is_a_first_run() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let module = crate::spec::loaded().modules.first().unwrap();
        let asked = module
            .settings
            .iter()
            .find(|s| !s.first && !s.kind.secret())
            .unwrap();
        assert!(started(Some("MODULE_LANGUAGE='en'\n")).ctx.first);
        let answered = format!("MODULE_LANGUAGE='en'\n{}='answered'\n", asked.name);
        assert!(!started(Some(&answered)).ctx.first);
    }

    /// A language edited by hand as a locale speaks its catalog, and the scripts get its code.
    #[test]
    fn a_kept_language_written_as_a_locale_speaks_its_catalog() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(other) = crate::i18n::langs()
            .into_iter()
            .map(|l| l.code)
            .find(|code| *code != crate::i18n::SOURCE)
        else {
            return;
        };
        let locale = format!("{}_{}.UTF-8", other, other.to_uppercase());
        let app = started(Some(&format!("MODULE_LANGUAGE='{locale}'\n")));
        let spoken = crate::i18n::current().code.clone();
        crate::i18n::set(crate::i18n::SOURCE);
        assert_eq!(app.depth(), 2, "the dashboard and the wordmark");
        assert_eq!(
            (spoken.as_str(), app.ctx.store.language.as_str()),
            (other.as_str(), other.as_str())
        );
    }

    /// From the margin to the right edge.
    #[test]
    fn the_row_under_the_cursor_lies_on_the_surface() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _) = app(true);
        answered(&mut app);
        let shown = screen(&mut app, &mut term);
        let (y, line) = shown
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("Install now"))
            .expect("the start row");
        let x = line.find("Install now").unwrap() as u16;
        let buffer = term.backend().buffer();
        let selection = app.ctx.style.selection;
        assert_eq!(buffer[(x, y as u16)].bg, selection, "under the label");
        assert_eq!(
            buffer[(x, y as u16)].fg,
            app.ctx.style.color(crate::ui::Tone::Current),
            "the label in the color for the surface"
        );
        assert_eq!(buffer[(x - 2, y as u16)].bg, selection, "under the cursor");
        assert_eq!(
            buffer[(line.len() as u16 - 6, y as u16)].bg,
            selection,
            "to the edge"
        );
        let under = line.find("Username").map(|_| y + 2).unwrap_or(y + 2) as u16;
        assert_ne!(buffer[(x, under)].bg, selection, "one row only");
    }

    #[test]
    fn typing_puts_the_terminals_cursor_after_the_text() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _) = app(true);
        answered(&mut app);
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Char('f')]);
        type_text(&mut app, "Dis");
        let shown = screen(&mut app, &mut term);
        let at = term.get_cursor_position().unwrap();
        let line = shown.lines().nth(at.y as usize).unwrap();
        assert_eq!(
            line.find("Dis").map(|i| line[..i].chars().count() + 3),
            Some(at.x as usize),
            "the cursor stands after what was typed: {line}"
        );
    }

    /// Every page, opened as in the app.
    fn every_page(app: &App) -> Vec<Box<dyn Page>> {
        let module = app.ctx.module;
        let f = crate::script::Failure {
            unit: "Install the base".into(),
            script: "setup/tasks/base/task.sh".into(),
            line: 2,
            code: 1,
            command: "false".into(),
            stderr: "boom".into(),
            ..Default::default()
        };
        vec![
            Box::new(pages::dashboard::DashboardPage::new()),
            Box::new(pages::language::LanguagePage::new()),
            Box::new(pages::language::LangPage::new(pages::Then::Pop)),
            Box::new(pages::splash::SplashPage::after(100)),
            Box::new(pages::splash::SplashPage::after(2000)),
            Box::new(pages::question::QuestionPage::setting(
                module.setting("TUX_HOST").unwrap(),
                pages::Then::Pop,
            )),
            Box::new(pages::password::PasswordPage::new(
                module.setting("TUX_PASSWORD").unwrap(),
                pages::Then::Pop,
            )),
            Box::new(pages::gate::GatePage::new(pages::Then::Opening)),
            Box::new(pages::presets::PresetsPage::new()),
            Box::new(pages::confirm::YesNoPage::reset()),
            Box::new(pages::report::ReportPage::new(
                "report r".into(),
                "R".into(),
                "Done\n\nAll of it.".into(),
                true,
                pages::report::Close::PopN(1),
            )),
            Box::new(pages::failure::FailurePage::new(
                "failure f".into(),
                "F".into(),
                Some("It said no.".into()),
                f.clone(),
                vec![crate::ui::detail::Act::new("Back", |_| Flow::Pop)],
            )),
            Box::new(pages::results::ResultsPage::new(
                "1 of 2 tests passed".into(),
                vec![("Install the base".into(), None, f)],
            )),
            Box::new(pages::leave::LeavePage::new(&app.ctx, false, true)),
            Box::new(pages::run::RunPage::new(&app.ctx)),
        ]
    }

    fn report() -> Box<dyn Page> {
        Box::new(pages::report::ReportPage::new(
            "report update".into(),
            "Update".into(),
            "Up to date".into(),
            false,
            pages::report::Close::PopN(1),
        ))
    }

    /// Every key that goes on or back closes it. None of them opens the way out.
    #[test]
    fn a_report_closes_on_every_key_that_goes_on_or_back() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        for key in [
            Key::Enter,
            Key::Right,
            Key::Char('l'),
            Key::Esc,
            Key::Left,
            Key::Char('h'),
            Key::Backspace,
        ] {
            let (mut app, mut term, _rx) = app(false);
            answered(&mut app);
            open(&mut app, report());
            screen(&mut app, &mut term);
            press(&mut app, &[key]);
            assert_eq!(app.depth(), 1, "{key:?} led to {:?}", app.titles());
        }
    }

    /// The headline asks, so the header stays on the page that asked.
    #[test]
    fn a_confirmation_adds_nothing_to_the_path() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        let before = screen(&mut app, &mut term);
        open(&mut app, Box::new(pages::confirm::YesNoPage::reset()));
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("Reset all answers?"), "{shown}");
        let header = |screen: &str| {
            screen
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(str::to_owned)
        };
        assert_eq!(header(&shown), header(&before), "{shown}");
    }

    /// The first character ends the splash, and the page under it never asked for the rest.
    #[test]
    fn a_paste_ends_the_splash_and_goes_no_further() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        open(&mut app, Box::new(pages::splash::SplashPage::after(100)));
        screen(&mut app, &mut term);
        app.handle(Msg::Paste("fq".into()));
        let shown = screen(&mut app, &mut term);
        assert_eq!(app.depth(), 1, "{:?}", app.titles());
        assert!(!app.done() && !shown.contains("Filter"), "{shown}");
    }

    #[test]
    fn ctrl_c_leaves_from_a_text_box() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app(false);
        answered(&mut app);
        let host = app.ctx.module.setting("TUX_HOST").unwrap();
        open(
            &mut app,
            Box::new(pages::question::QuestionPage::setting(
                host,
                pages::Then::Pop,
            )),
        );
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Ctrl('c')]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("› Leave"), "{shown}");
    }

    /// Back on an action's failure leaves the pages the action opened, as its row does.
    #[test]
    fn back_on_a_failure_acts_as_its_last_row() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _rx) = app(false);
        answered(&mut app);
        open(&mut app, report());
        let act = crate::ui::detail::Act::new("Back", |_| Flow::PopN(2)).does(Does::Back);
        open(
            &mut app,
            Box::new(pages::failure::FailurePage::new(
                "failure f".into(),
                "F".into(),
                None,
                crate::script::Failure::default(),
                vec![act],
            )),
        );
        screen(&mut app, &mut term);
        press(&mut app, &[Key::Esc]);
        assert_eq!(app.depth(), 1, "{:?}", app.titles());
    }

    /// A list that takes an own entry opens on it where the answer is none of its options.
    #[test]
    fn an_own_entry_is_offered_again() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, rx) = app_with(
            &[(
                "type: list\n      title: Disk",
                "type: open-list\n      title: Disk",
            )],
            false,
        );
        answered(&mut app);
        app.ctx.store.set("TUX_DISK", "sdz");
        let disk = app.ctx.module.setting("TUX_DISK").unwrap();
        open(
            &mut app,
            Box::new(pages::question::QuestionPage::setting(
                disk,
                pages::Then::Pop,
            )),
        );
        settle(&mut app, &mut term, &rx);
        press(&mut app, &[Key::Enter]);
        let shown = screen(&mut app, &mut term);
        assert!(shown.contains("sdz") && !shown.contains("sda"), "{shown}");
    }

    /// A terminal can shrink to one cell. No page may panic there.
    #[test]
    fn every_page_draws_at_any_size() {
        let (mut app, _, _) = app(true);
        answered(&mut app);
        for (w, h) in [
            (1, 1),
            (2, 2),
            (8, 3),
            (20, 5),
            (39, 8),
            (120, 2),
            (3, 60),
            (80, 24),
        ] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            for page in every_page(&app) {
                app.pages.truncate(1);
                app.push(page);
                screen(&mut app, &mut term);
            }
        }
    }

    /// The console font covers letters and codepage 437, nothing else.
    #[test]
    fn every_page_keeps_to_the_consoles_glyphs() {
        let _lang = crate::i18n::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::i18n::set("en");
        let (mut app, mut term, _) = app(true);
        answered(&mut app);
        app.ctx.style = Style::new(&crate::spec::loaded().product, true);
        let allowed = crate::ui::glyphs();
        for page in every_page(&app) {
            app.pages.truncate(1);
            app.push(page);
            let shown = screen(&mut app, &mut term);
            let foreign: String = shown
                .chars()
                .filter(|c| !c.is_ascii() && !c.is_alphabetic() && !allowed.contains(*c))
                .collect();
            assert!(foreign.is_empty(), "{foreign:?} in\n{shown}");
        }
    }

    /// Not a check: the real product on a dry run, to look at the pages.
    /// `cargo test preview -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn preview() {
        let dir = std::env::temp_dir().join("arch-os-preview");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_current_dir(&dir).unwrap();
        let module = crate::spec::loaded()
            .module(&std::env::var("PREVIEW_MODULE").unwrap_or("installer".into()))
            .unwrap();
        // A saved language skips the language page.
        if let Ok(code) = std::env::var("PREVIEW_LANGUAGE") {
            std::fs::write(
                dir.join(format!("{}.conf", module.id)),
                format!("MODULE_LANGUAGE='{code}'\n"),
            )
            .unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::new(
            Start {
                module,
                dry_run: true,
                kiosk: false,
                unattended: false,
                trace: None,
            },
            &dir,
            tx,
            Arc::new(|| {}),
            std::env::var("PREVIEW_CONSOLE").is_ok(),
        )
        .unwrap();
        app.start();
        let mut term = Terminal::new(TestBackend::new(95, 25)).unwrap();
        let keys = std::env::var("PREVIEW_KEYS").unwrap_or_default();
        for step in std::iter::once("").chain(keys.split(',')) {
            for key in step.split(' ').filter(|k| !k.is_empty()) {
                let k = match key {
                    "enter" => Key::Enter,
                    "esc" => Key::Esc,
                    "down" => Key::Down,
                    "up" => Key::Up,
                    "f" => Key::Char('f'),
                    "q" => Key::Char('q'),
                    word => {
                        type_text(&mut app, word);
                        continue;
                    }
                };
                app.handle(Msg::Key(k));
            }
            std::thread::sleep(Duration::from_millis(2000));
            settle(&mut app, &mut term, &rx);
            println!("{}\n{}", "=".repeat(95), screen(&mut app, &mut term));
        }
    }
}
