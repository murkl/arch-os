//! Run page: every task with a mark, filled from the top, and on tab the running task and its
//! output, also logged. The module's script goes through them and reports each, and the
//! outcome takes the page's place.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::message::{Act, MessagePage};
use crate::i18n::{t, tf};
use crate::script::{Ending, Event, Failure, Session, Task};
use crate::spec::SUCCESS;
use crate::ui::draw::{cut, put, wrap};
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Pending,
    Ran,
    Broken,
}

/// Display time of a simulated task, long enough to read its row.
const SIMULATED: Duration = Duration::from_secs(1);
/// Lines the text view keeps: more than any console has rows, however they wrap.
const KEPT: usize = 1000;

/// What tab shows: the running task and its output.
#[derive(Default)]
struct Section {
    title: String,
    lines: VecDeque<String>,
    /// The line being redrawn in place.
    drawing: Option<String>,
}

impl Section {
    fn keep(&mut self, line: String) {
        if self.lines.len() == KEPT {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.drawing = None;
    }

    /// The title, then after a blank row the newest output lines that fit with the redrawn line
    /// last. Long lines wrap.
    fn draw(&self, area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        let s = &ctx.style;
        if area.height == 0 {
            return;
        }
        let w = usize::from(area.width);
        let y = area.y;
        put(
            buf,
            area.x,
            y,
            &cut(&self.title, w, s.glyphs.ellipsis),
            area.width,
            s.bold(Tone::Normal),
        );
        let top = y + 2;
        let height = usize::from(area.bottom().saturating_sub(top));
        let mut rows = Vec::new();
        for line in self.lines.iter().chain(&self.drawing).rev() {
            rows.extend(wrap(line, w).into_iter().rev());
            if rows.len() >= height {
                break;
            }
        }
        rows.truncate(height);
        for (y, row) in (top..).zip(rows.iter().rev()) {
            put(buf, area.x, y, row, area.width, s.tone(Tone::Normal));
        }
    }
}

#[derive(Default)]
pub struct RunPage {
    /// Empty until the script told its plan.
    tasks: Vec<Task>,
    marks: Vec<Mark>,
    at: usize,
    session: Option<Session>,
    section: Section,
    /// Shows the text view instead of the list.
    text: bool,
    /// Failures the run went past: task title, the declared text for a chosen status, failure.
    passed: Vec<(String, Option<String>, Failure)>,
    /// The one that ends the run, told once the script ended too.
    broken: Option<(Option<String>, Failure)>,
    started: Option<Instant>,
}

impl RunPage {
    pub fn new() -> RunPage {
        RunPage::default()
    }

    fn elapsed(&self) -> Duration {
        self.started.map_or(Duration::ZERO, |at| at.elapsed())
    }

    /// The declared text for a status task `at` chose, and its failure.
    fn failure(&self, at: usize, ending: Ending, ctx: &Ctx) -> (Option<String>, Failure) {
        let task = &self.tasks[at];
        let script = format!("{}/tasks/{}.sh", ctx.module.id, task.id);
        let f = Failure::new(&t(&task.title), &script, ending);
        let none = BTreeMap::new();
        let declared = ctx.module.tasks.get(&task.id);
        (ctx.told(declared.map_or(&none, |d| &d.errors), &f), f)
    }

    /// A task allowed to fail is noted and passed. Any other ends the run.
    fn ended(&mut self, at: usize, result: Result<(), Ending>, ctx: &Ctx) {
        self.at = at + 1;
        let Err(ending) = result else {
            self.marks[at] = Mark::Ran;
            return;
        };
        let (said, f) = self.failure(at, ending, ctx);
        self.marks[at] = Mark::Broken;
        if self.tasks[at].optional {
            crate::warn!("{}: {f}", self.tasks[at].title);
            self.passed.push((t(&self.tasks[at].title), said, f));
        } else {
            self.broken = Some((said, f));
        }
    }

    /// Ends the run with `f`, in the declared words or the runtime's.
    fn fell(&mut self, said: Option<String>, f: &Failure, ctx: &mut Ctx) -> Flow {
        crate::error!("run: failed: {f}");
        // Back asks first where only this page shows the failure.
        let act = match said {
            Some(_) => Act::new(t("Back"), |_| Flow::Home),
            None => Act::new(t("Back to the dashboard"), |_| {
                let text = [
                    t("Back to the dashboard?"),
                    t("The error is dismissed. The log is kept."),
                ];
                Flow::Push(Box::new(MessagePage::ask(&text.join("\n\n"), |yes, _| {
                    if yes { Flow::Home } else { Flow::Pop }
                })))
            }),
        };
        let said = said.unwrap_or_else(|| t("Failed"));
        let acts = vec![act.does(Does::Back)];
        end(&said, true, Some(f), Vec::new(), acts, ctx)
    }

    /// Ends a run that never reached a task.
    fn stillborn(&mut self, why: String, ctx: &mut Ctx) -> Flow {
        let f = Failure::new("", &ctx.module.script(), Ending::unstarted(why));
        self.fell(None, &f, ctx)
    }

    fn done(&mut self, ctx: &mut Ctx) -> Flow {
        crate::info!("run: ok");
        let mut acts = Vec::new();
        if !self.passed.is_empty() {
            let failed = std::mem::take(&mut self.passed);
            let count = failed.len().to_string();
            let mut act = Act::new(t("Failed optional tasks"), move |_| {
                Flow::Push(Box::new(MessagePage::failures(failed.clone())))
            });
            act.note = Some((count, Tone::Warn));
            acts.push(act.does(Does::Open));
        }
        for action in ctx.rows(&SUCCESS) {
            let open = move |ctx: &mut Ctx| super::action::open(ctx, action);
            acts.push(Act::new(t(&action.title), open).describe(t(&action.description)));
        }
        let leave =
            |ctx: &mut Ctx| Flow::Push(Box::new(super::leave::LeavePage::new(ctx, false, false)));
        acts.push(Act::new(t("Continue"), leave).does(Does::Continue));
        let report = ctx.module.report.as_ref().map(|r| ctx.expand(&t(r)));
        let facts = vec![(t("Duration"), clock(self.elapsed()))];
        end(
            &report.unwrap_or_else(|| t("Done")),
            false,
            None,
            facts,
            acts,
            ctx,
        )
    }

    /// Tasks with their marks, scrolled to the cursor.
    fn draw_list(&self, area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        let s = &ctx.style;
        let rows = usize::from(area.height);
        if rows == 0 {
            return;
        }
        let top = if self.at >= rows {
            (self.at + 1 - rows).min(self.tasks.len().saturating_sub(rows))
        } else {
            0
        };
        for (y, (i, task)) in (area.y..).zip(self.tasks.iter().enumerate().skip(top).take(rows)) {
            let (mark, style) = match self.marks[i] {
                Mark::Ran => (Some((s.glyphs.ok, Tone::Accent)), s.tone(Tone::Muted)),
                Mark::Broken => (Some((s.glyphs.fail, Tone::Error)), s.tone(Tone::Muted)),
                Mark::Pending if i == self.at => {
                    (Some((s.spinner(), Tone::Accent)), s.bold(Tone::Normal))
                }
                Mark::Pending => (None, s.tone(Tone::Muted)),
            };
            if let Some((glyph, tone)) = mark
                && area.x >= 2
            {
                put(buf, area.x - 2, y, glyph, 1, s.tone(tone));
            }
            put(
                buf,
                area.x,
                y,
                &cut(&t(&task.title), area.width as usize, s.glyphs.ellipsis),
                area.width,
                style,
            );
        }
    }
}

/// The result page in place of the run. Typed inputs are forgotten, success or not.
fn end(
    words: &str,
    stopped: bool,
    failure: Option<&Failure>,
    facts: Vec<(String, String)>,
    acts: Vec<Act>,
    ctx: &mut Ctx,
) -> Flow {
    ctx.store.forget();
    Flow::Replace(Box::new(MessagePage::end(
        words, stopped, failure, facts, acts,
    )))
}

fn clock(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

impl Page for RunPage {
    fn title(&self) -> String {
        String::new()
    }

    /// Saves all answers first, since the script reads them from the file.
    fn opened(&mut self, ctx: &mut Ctx) -> Flow {
        if let Err(e) = ctx.store.save() {
            return self.stillborn(format!("{}: {e}", ctx.store.path().display()), ctx);
        }
        let env = ctx.env();
        ctx.spawn(move || Data::Plan(crate::script::plan(&env)));
        Flow::Stay
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let s = ctx.style;
        if area.x >= 2 {
            put(
                buf,
                area.x - 2,
                area.y,
                s.spinner(),
                1,
                s.tone(Tone::Accent),
            );
        }
        put(
            buf,
            area.x,
            area.y,
            &tf("Running · {{time}}", &[("time", &clock(self.elapsed()))]),
            area.width,
            s.bold(Tone::Normal),
        );
        let below = Rect::new(
            area.x,
            area.y + 2,
            area.width,
            area.height.saturating_sub(2),
        );
        if self.text {
            self.section.draw(below, buf, ctx);
        } else {
            self.draw_list(below, buf, ctx);
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        let view = match self.text {
            true => Does::Compact,
            false => Does::Details,
        };
        vec![("tab", view), ("esc", Does::Stop)]
    }

    /// Killing a half-finished package transaction is worse than waiting, so only leaving works
    /// while a task runs.
    fn key(&mut self, key: Key, _: &mut Ctx) -> Flow {
        match key.nav(false) {
            Some(Nav::Back | Nav::Quit) => return Flow::Ignored,
            _ if key == Key::Tab => self.text = !self.text,
            _ => {}
        }
        Flow::Stay
    }

    fn run(&mut self, event: Event, ctx: &mut Ctx) -> Flow {
        match event {
            Event::Line(line) => self.section.keep(line),
            Event::Drawn(line) => self.section.drawing = Some(line),
            Event::Start(id) => {
                self.at = self.tasks.iter().position(|t| t.id == id).unwrap_or(0);
                self.section = Section {
                    title: self.tasks.get(self.at).map_or(id, |task| t(&task.title)),
                    ..Section::default()
                };
            }
            Event::End(id, result) => {
                if let Some(at) = self.tasks.iter().position(|t| t.id == id) {
                    self.ended(at, result, ctx);
                }
            }
            Event::Exit(result) => {
                self.session = None;
                return match (result, self.broken.take()) {
                    (Ok(()), _) => self.done(ctx),
                    (Err(_), Some((said, f))) => self.fell(said, &f, ctx),
                    // The script's own checks, or its end by a signal.
                    (Err(ending), None) => {
                        let f = Failure::new("", &ctx.module.script(), ending);
                        let said = ctx.told(&BTreeMap::new(), &f);
                        self.fell(said, &f, ctx)
                    }
                };
            }
        }
        Flow::Stay
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        match data {
            Data::Plan(Ok(tasks)) => {
                crate::info!("run: {} tasks", tasks.len());
                self.marks = vec![Mark::Pending; tasks.len()];
                self.tasks = tasks;
                self.started = Some(Instant::now());
                self.session = ctx.work(&self.tasks, SIMULATED);
                Flow::Stay
            }
            Data::Plan(Err(why)) => self.stillborn(why, ctx),
            _ => Flow::Stay,
        }
    }

    fn note(&self, _: &Ctx) -> Option<String> {
        let of = self.tasks.len();
        (of > 0).then(|| {
            tf(
                "{{at}} of {{of}}",
                &[("at", &(self.at + 1).min(of)), ("of", &of)],
            )
        })
    }

    fn root(&self) -> bool {
        true
    }

    fn holds(&self) -> bool {
        true
    }

    fn running(&self) -> bool {
        true
    }

    fn stop(&mut self, ctx: &mut Ctx) -> (Option<Session>, Flow) {
        crate::warn!("run: stopped");
        let task = self.tasks.get(self.at);
        let facts = task.map(|task| (t("Task"), t(&task.title)));
        let back = Act::new(t("Back"), |_| Flow::Home).does(Does::Back);
        let facts = facts.into_iter().collect();
        let flow = end(&t("Stopped"), true, None, facts, vec![back], ctx);
        (self.session.take(), flow)
    }

    fn animating(&self, _: &Ctx) -> bool {
        true
    }
}
