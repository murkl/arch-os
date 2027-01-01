//! Terminal UI: a page stack drawn into a cell buffer.

mod app;
mod draw;
mod input;
mod list;
mod pages;
mod style;

pub use app::App;
pub use style::Style;

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::script::{self, Ending, Failure, Session};
use crate::spec::{self, Module, Setting, Shell};
use crate::store::Store;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Esc,
    Backspace,
    AltBackspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    WheelUp,
    WheelDown,
}

/// Navigation meaning of a key. In a text box, only keys that cannot be typed have one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Open,
    Back,
    Quit,
    Filter,
}

impl Key {
    pub fn nav(self, typing: bool) -> Option<Nav> {
        let nav = match self {
            Key::Up | Key::WheelUp => Nav::Up,
            Key::Down | Key::WheelDown => Nav::Down,
            Key::PageUp => Nav::PageUp,
            Key::PageDown => Nav::PageDown,
            Key::Enter => Nav::Open,
            Key::Esc => Nav::Back,
            Key::Ctrl('c') => Nav::Quit,
            _ if typing => return None,
            Key::Home | Key::Char('g') => Nav::Top,
            Key::End | Key::Char('G') => Nav::Bottom,
            Key::Char('k') => Nav::Up,
            Key::Char('j') => Nav::Down,
            Key::Char('l') | Key::Right => Nav::Open,
            Key::Char('h') | Key::Left | Key::Backspace => Nav::Back,
            Key::Char('q') => Nav::Quit,
            Key::Char('f') | Key::Char('/') => Nav::Filter,
            _ => return None,
        };
        Some(nav)
    }

    /// Only moving and typing repeat when held, so a held enter does not answer the next question.
    pub fn repeats(self, typing: bool) -> bool {
        matches!(
            self.nav(false),
            Some(Nav::Up | Nav::Down | Nav::PageUp | Nav::PageDown)
        ) || typing && matches!(self, Key::Char(_) | Key::Backspace | Key::AltBackspace)
    }
}

/// What a key does, as the footer names it. Every page takes its words from here, and they are
/// the System Manager's, so one deed reads the same in every Arch OS program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Choose,
    Scroll,
    Open,
    Run,
    Answer,
    Use,
    Details,
    Compact,
    Filter,
    CloseFilter,
    Reload,
    Continue,
    /// Back, where that leads to the dashboard.
    Back,
    Menu,
    /// Back to the step before on the same page, so never the dashboard.
    Return,
    Stop,
    Quit,
}

impl Does {
    pub fn label(self) -> String {
        use crate::i18n::t;
        match self {
            Does::Choose => t("choose"),
            Does::Scroll => t("scroll"),
            Does::Open => t("open"),
            Does::Run => t("run"),
            Does::Answer => t("answer"),
            Does::Use => t("use"),
            Does::Details => t("details"),
            Does::Compact => t("compact"),
            Does::Filter => t("filter"),
            Does::CloseFilter => t("close filter"),
            Does::Reload => t("reload"),
            Does::Continue => t("continue"),
            Does::Back => t("back"),
            Does::Menu => t("dashboard"),
            Does::Return => t("back"),
            Does::Stop => t("stop"),
            Does::Quit => t("quit"),
        }
    }
}

/// Heading of every page. Not translated, it is a name.
pub const TITLE: &str = "Arch OS";

/// Animation step: the spinner turns once per beat. Waking on the beat keeps frames evenly
/// spaced, and no frame repeats the one before.
pub const BEAT: Duration = Duration::from_millis(120);
/// Frame of smooth motion, and the minimum time between two draws.
pub const FRAME: Duration = Duration::from_millis(16);
/// Beat of a page without animation.
const IDLE: Duration = Duration::from_millis(500);

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

pub fn beats(now: Instant, pace: Duration) -> u64 {
    (now.saturating_duration_since(epoch()).as_nanos() / pace.as_nanos()) as u64
}

fn next_beat(now: Instant, pace: Duration) -> Instant {
    let start = epoch();
    if now < start {
        return start;
    }
    start + Duration::from_nanos((beats(now, pace) + 1) * pace.as_nanos() as u64)
}

pub type PageId = u64;

/// Script that takes over the terminal, run by the driver between two frames.
pub type Handover = Box<dyn FnOnce() -> Result<(), Ending> + Send>;

/// Result of a page's background job.
pub enum Data {
    Said(pages::gate::Said),
    Answers(pages::question::Answers),
    /// The tasks of the run, or why there are none to tell.
    Plan(Result<Vec<script::Task>, String>),
    /// A password and whether its check passed.
    Tried(String, bool),
    /// A failed action's failure, and its first fallback this machine has.
    Fallback(Box<Failure>, Option<&'static spec::Action>),
    /// Everything running behind the leaving page has stopped.
    Halted,
}

pub enum Msg {
    Key(Key),
    /// Keyboard repeat of a held key.
    Held(Key),
    Tick,
    Resize,
    Data(PageId, Data),
    Run(PageId, script::Event),
    /// Result of the header's status check.
    Status(bool),
    /// Action id and whether its requirements hold on this machine.
    Offered(String, bool),
    /// Setting name and the value it falls back to, since this machine took the saved one not.
    Reverted(String, String),
    /// Bracketed paste, typed into a focused text box.
    Paste(String),
    /// SIGTERM, SIGHUP or SIGINT: the work stops and the program ends.
    Stop,
}

pub enum Flow {
    Stay,
    /// Key unused by the page. The app then handles back, quit and abort.
    Ignored,
    Push(Box<dyn Page>),
    Replace(Box<dyn Page>),
    Pop,
    /// Several pages at once, such as an action's after it succeeds.
    PopN(usize),
    /// Pops all pages but the dashboard.
    Home,
    Quit,
}

impl Flow {
    /// The next page in place of this one, not on top of it.
    fn in_place(self) -> Flow {
        match self {
            Flow::Push(page) => Flow::Replace(page),
            flow => flow,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Accent,
    /// Cursor row and its mark, on the surface background.
    Current,
    Ok,
    Warn,
    Error,
}

pub trait Page {
    /// Name in the header path. Empty adds no segment.
    fn title(&self) -> String;
    /// Once on the stack, before the first draw.
    fn opened(&mut self, _ctx: &mut Ctx) -> Flow {
        Flow::Stay
    }
    fn draw(
        &mut self,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::buffer::Buffer,
        ctx: &mut Ctx,
    );
    /// Footer keys as key and deed.
    fn hints(&self, ctx: &Ctx) -> Vec<(&'static str, Does)>;
    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow;
    fn data(&mut self, _data: Data, _ctx: &mut Ctx) -> Flow {
        Flow::Stay
    }
    fn run(&mut self, _event: script::Event, _ctx: &mut Ctx) -> Flow {
        Flow::Stay
    }
    fn tick(&mut self, _ctx: &mut Ctx) -> Flow {
        Flow::Stay
    }
    /// A text box has focus, so letters are typed instead of read as commands.
    fn typing(&self) -> bool {
        false
    }
    /// The driver wakes on every beat.
    fn animating(&self, _ctx: &Ctx) -> bool {
        false
    }
    /// Beat while animating. Smooth motion overrides the spinner beat.
    fn pace(&self) -> Duration {
        BEAT
    }
    /// Full screen, without header and footer.
    fn bare(&self) -> bool {
        false
    }
    /// Back leaves instead of popping, as during a run.
    fn holds(&self) -> bool {
        false
    }
    /// Work runs that leaving stops, so the leave page warns of it.
    fn running(&self) -> bool {
        false
    }
    /// The leave page itself, so leaving does not open it twice.
    fn leaving(&self) -> bool {
        false
    }
    /// Ends the work: hands over the running script to be stopped, and where the page goes once
    /// it is on top again.
    fn stop(&mut self, _ctx: &mut Ctx) -> (Option<Session>, Flow) {
        (None, Flow::Stay)
    }
    /// Back on top after the page above closed.
    fn resumed(&mut self, _ctx: &mut Ctx) -> Flow {
        Flow::Stay
    }
    /// Header right side in place of the status, such as the question counter of a run.
    fn note(&self, _ctx: &Ctx) -> Option<String> {
        None
    }
    /// The dashboard. The header path starts here and is not drawn.
    fn home(&self) -> bool {
        false
    }
    /// The header path restarts here, for pages in sequence instead of nested.
    fn root(&self) -> bool {
        false
    }
}

pub struct Ctx {
    pub module: &'static Module,
    pub store: Store,
    pub style: Style,
    /// Last status check result, `None` before the first.
    pub status: Option<bool>,
    /// Last requirement check per action id. Actions without requirements never appear.
    pub offered: BTreeMap<String, bool>,
    /// No answer file existed at start. Read once before the first save.
    pub first: bool,
    /// Leaving starts the program again.
    pub kiosk: bool,
    /// The machine passed its checks this session.
    pub gated: bool,
    pub presets_seen: bool,
    /// Question count at the start of the opening wizard, for its counter.
    pub wizard: usize,
    /// Page that decided to leave. Everything behind it is stopped, then it gets `Data::Halted`.
    pub halt: Option<PageId>,
    /// Something runs behind the top page that leaving stops.
    pub behind: bool,
    /// Rereads the status, since an action may have changed it.
    pub recheck: std::cell::Cell<bool>,
    /// With the page that hands over, which takes the result.
    pub handover: Option<(PageId, Handover)>,
    /// Text box cursor position this frame, for the terminal cursor.
    pub cursor: std::cell::Cell<Option<(u16, u16)>>,
    /// Background jobs under way, for the spinner.
    pending: std::cell::Cell<usize>,
    tx: Sender<Msg>,
    page: PageId,
}

impl Ctx {
    /// Runs a job off the drawing thread and sends what it returns.
    fn send(&self, job: impl FnOnce() -> Option<Msg> + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(msg) = job() {
                let _ = tx.send(msg);
            }
        });
    }

    /// Runs a job off the drawing thread for the calling page, which gets its result.
    pub fn spawn(&self, job: impl FnOnce() -> Data + Send + 'static) {
        let page = self.page;
        self.pending.set(self.pending.get() + 1);
        self.send(move || Some(Msg::Data(page, job())));
    }

    /// Hands the calling page the events of what `start` starts.
    fn follow<F>(&self, start: F) -> Option<Session>
    where
        F: FnOnce(Box<dyn Fn(script::Event) + Send>) -> Result<Session, String>,
    {
        let page = self.page;
        let tx = self.tx.clone();
        let sink = move |e| drop(tx.send(Msg::Run(page, e)));
        start(Box::new(sink))
            .map_err(|stderr| {
                let ending = Ending::unstarted(stderr);
                self.send(move || Some(Msg::Run(page, script::Event::Exit(Err(ending)))));
            })
            .ok()
    }

    /// Starts an action for the calling page. A dry run ends at once.
    pub fn act(&self, shell: &Shell) -> Option<Session> {
        if self.store.dry_run() {
            crate::info!("{}: simulated", shell.0);
            let page = self.page;
            self.send(move || Some(Msg::Run(page, script::Event::Exit(Ok(())))));
            return None;
        }
        self.follow(|sink| script::act(shell, &self.env(), sink))
    }

    /// Starts the run for the calling page. A dry run goes through its tasks, each for the time
    /// `shown`.
    pub fn work(&self, tasks: &[script::Task], shown: Duration) -> Option<Session> {
        if self.store.dry_run() {
            let (page, tx) = (self.page, self.tx.clone());
            let ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
            std::thread::spawn(move || {
                let tell = |e| drop(tx.send(Msg::Run(page, e)));
                for id in ids {
                    tell(script::Event::Start(id.clone()));
                    std::thread::sleep(shown);
                    tell(script::Event::End(id, Ok(())));
                }
                tell(script::Event::Exit(Ok(())));
            });
            return None;
        }
        // Text the tasks write into the system, in the interface language.
        let texts = self.module.tasks.values().flat_map(|t| &t.texts);
        let texts = texts.map(|(name, text)| (name.clone(), crate::i18n::t(text)));
        let mut env = self.env();
        env.extend(texts);
        self.follow(|sink| script::work(&env, sink))
    }

    pub fn page_id(&self) -> PageId {
        self.page
    }

    pub fn take_handover(&mut self) -> Option<(PageId, Handover)> {
        self.handover.take()
    }

    pub fn busy(&self) -> bool {
        self.pending.get() > 0
    }

    /// Every required action passed. Hidden until their checks answer.
    pub fn has(&self, action: &spec::Action) -> bool {
        action.requires.is_empty() || self.offered.get(&action.id).copied().unwrap_or(false)
    }

    /// The named actions this machine has, in list order.
    pub fn rows(&self, names: &[impl AsRef<str>]) -> Vec<&'static spec::Action> {
        self.module
            .named(names)
            .into_iter()
            .filter(|a| self.has(a))
            .collect()
    }

    /// Checks requirements off the drawing thread. Old results stay until replaced, so rows do not
    /// blink out.
    pub fn look(&self) {
        let dry = self.store.dry_run();
        for action in self
            .module
            .actions
            .values()
            .filter(|a| !a.requires.is_empty())
        {
            let env = self.store.env();
            self.send(move || {
                let yes = dry || action.requires.iter().all(|c| script::run(c, &env).is_ok());
                Some(Msg::Offered(action.id.clone(), yes))
            });
        }
    }

    /// Whether `s` is asked before a run or an action. Blocks, since the next page depends on it.
    pub fn asks(&self, s: &Setting) -> bool {
        let holds = |c| script::run(c, &self.store.env()).is_ok();
        self.store.applies(&s.when) && (self.store.dry_run() || s.requires.iter().all(holds))
    }

    /// Blocks, since a console keymap must load before the next keystroke. A failure is logged and
    /// the answer stays, as the person sees the effect.
    pub fn apply(&self, s: &Setting) -> Result<(), String> {
        let Some(shell) = &s.apply else { return Ok(()) };
        script::run(shell, &self.store.env())
            .map(|_| ())
            .inspect_err(|e| {
                crate::warn!("apply for {}: {e}", s.name);
            })
    }

    /// Reapplies every answer off the drawing thread, at start and after a profile. A failed one
    /// reverts to its default to be asked again, since nobody saw it fail.
    pub fn settle(&self) {
        for s in &self.module.settings {
            let Some(shell) = &s.apply else { continue };
            if self.store.get(&s.name).is_empty() {
                continue;
            }
            let env = self.store.env();
            self.send(move || {
                let e = script::run(shell, &env).err()?;
                crate::warn!("apply for {}: {e}", s.name);
                Some(Msg::Reverted(s.name.clone(), s.default.clone()))
            });
        }
    }

    /// A failure is only logged, since an unsaved run asks again from the start.
    pub fn save(&self) {
        if let Err(e) = self.store.save() {
            crate::error!("{}: {e}", self.store.path().display());
        }
    }

    /// Fills answers into text, a bool as a word.
    pub fn expand(&self, text: &str) -> String {
        spec::text::expand(text, |name| crate::store::label(self.store.get(name)))
    }

    /// Declared text for a deliberate exit code: the caller's own first, then the one for all.
    pub fn told(&self, own: &BTreeMap<i32, spec::text::Text>, f: &Failure) -> Option<String> {
        let text = own.get(&f.code).or_else(|| self.module.errors.get(&f.code));
        f.deliberate
            .then(|| text.map(|t| self.expand(&crate::i18n::t(t))))?
    }

    /// Answers over the process environment, for a shell.
    pub fn env(&self) -> Vec<(String, String)> {
        self.store.env()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beat_falls_on_the_grid_whenever_it_is_asked_for() {
        let start = epoch();
        for offset in [0, 1, 119, 120, 121, 500, 12_345] {
            let now = start + Duration::from_millis(offset);
            let next = next_beat(now, BEAT);
            assert!(next > now);
            assert!(next - now <= BEAT);
            assert_eq!((next - start).as_nanos() % BEAT.as_nanos(), 0, "{offset}");
        }
    }
}
