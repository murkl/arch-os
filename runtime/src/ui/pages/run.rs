//! Run page: every task with a mark, filled from the top, and on tab the running task and its
//! output, also logged. A task's question interrupts the list, and the outcome takes its place.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::message::{Act, MessagePage};
use super::question::{self, QuestionPage};
use crate::i18n::{t, tf};
use crate::script::{Event, Failure, Session};
use crate::spec::{Options, SUCCESS, Task};
use crate::ui::draw::{cut, put, wrap};
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Pending,
    Ran,
    Skipped,
    Broken,
}

/// Next step of the current task.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Ask,
    Confirm,
    Run,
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

pub struct RunPage {
    steps: Vec<&'static Task>,
    marks: Vec<Mark>,
    at: usize,
    phase: Phase,
    session: Option<Session>,
    section: Section,
    /// Shows the text view instead of the list.
    text: bool,
    /// Failures the run went past: task title, the module's text for a chosen status, failure.
    passed: Vec<(String, Option<String>, Failure)>,
    started: Instant,
}

impl RunPage {
    pub fn new(ctx: &Ctx) -> RunPage {
        let steps: Vec<&'static Task> = ctx
            .module
            .tasks
            .iter()
            .filter(|t| ctx.store.applies(&t.when))
            .collect();
        crate::info!("run: {} tasks", steps.len());
        RunPage {
            marks: vec![Mark::Pending; steps.len()],
            steps,
            at: 0,
            phase: Phase::Ask,
            session: None,
            section: Section::default(),
            text: false,
            passed: Vec::new(),
            started: Instant::now(),
        }
    }

    /// Advances phase by phase until something runs or asks.
    fn step(&mut self, ctx: &mut Ctx) -> Flow {
        let Some(&task) = self.steps.get(self.at) else {
            return self.done(ctx);
        };
        match self.phase {
            Phase::Ask => {
                self.phase = Phase::Confirm;
                if let Some(ask) = &task.asks {
                    let answers = question::answers(ask, ctx);
                    ctx.spawn(move || Data::Answers(answers()));
                    return Flow::Stay;
                }
            }
            Phase::Confirm => {
                self.phase = Phase::Run;
                if let Some(confirm) = &task.confirm {
                    // No like every confirm, yes once a `yes_after` task has run.
                    let ran =
                        |(t, m): (&&Task, &Mark)| *m == Mark::Ran && task.yes_after.contains(&t.id);
                    let yes = self.steps.iter().zip(&self.marks).any(ran);
                    return Flow::Push(Box::new(MessagePage::ask(
                        &ctx.expand(&t(confirm)),
                        yes,
                        |yes, ctx| {
                            ctx.answered = Some(yes);
                            Flow::Pop
                        },
                    )));
                }
            }
            Phase::Run => {
                crate::info!("{}", task.title);
                self.section = Section {
                    title: t(&task.title),
                    ..Section::default()
                };
                let mut env = ctx.env();
                env.extend(
                    task.texts
                        .iter()
                        .map(|(name, text)| (name.clone(), t(text))),
                );
                let step = ctx.step(&t(&task.title), false, task.script.clone());
                self.session = ctx.run(step, env, SIMULATED);
                return Flow::Stay;
            }
        }
        self.step(ctx)
    }

    /// Marks the current task and goes on with the next.
    fn next(&mut self, mark: Mark, ctx: &mut Ctx) -> Flow {
        self.marks[self.at] = mark;
        self.at += 1;
        self.phase = Phase::Ask;
        self.step(ctx)
    }

    /// A task allowed to fail is noted and passed. Any other ends the run.
    fn fell(&mut self, f: Failure, ctx: &mut Ctx) -> Flow {
        let task = self.steps[self.at];
        let said = ctx.told(&task.errors, &f);
        if task.allow_failure {
            crate::warn!("{}: {f}", task.title);
            self.passed.push((t(&task.title), said, f));
            return self.next(Mark::Broken, ctx);
        }
        crate::error!("run: failed: {f}");
        // Back asks first where only this page shows the failure.
        let act = match said {
            Some(_) => Act::new(t("Back"), |_| Flow::Home),
            None => Act::new(t("Back to the dashboard"), |_| {
                let text = [
                    t("Back to the dashboard?"),
                    t("The error is dismissed. The log is kept."),
                ];
                Flow::Push(Box::new(MessagePage::ask(
                    &text.join("\n\n"),
                    false,
                    |yes, _| if yes { Flow::Home } else { Flow::Pop },
                )))
            }),
        };
        let said = said.unwrap_or_else(|| t("Failed"));
        end(
            &said,
            true,
            Some(&f),
            Vec::new(),
            vec![act.does(Does::Back)],
            ctx,
        )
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
        let facts = vec![(t("Duration"), clock(self.started.elapsed()))];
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
            (self.at + 1 - rows).min(self.steps.len().saturating_sub(rows))
        } else {
            0
        };
        for (y, (i, task)) in (area.y..).zip(self.steps.iter().enumerate().skip(top).take(rows)) {
            let (mark, style) = match self.marks[i] {
                Mark::Ran => (Some((s.glyphs.ok, Tone::Accent)), s.tone(Tone::Muted)),
                Mark::Skipped => (Some((s.glyphs.skip, Tone::Muted)), s.tone(Tone::Muted)),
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

    /// Saves all answers first, so a task copying the file hands on exactly these.
    fn opened(&mut self, ctx: &mut Ctx) -> Flow {
        ctx.save();
        self.step(ctx)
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
            &tf(
                "Running · {{time}}",
                &[("time", &clock(self.started.elapsed()))],
            ),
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
            Event::Exit(result) => {
                self.session = None;
                return match result {
                    Ok(()) => self.next(Mark::Ran, ctx),
                    Err(f) => self.fell(f, ctx),
                };
            }
        }
        Flow::Stay
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        let task = self.steps[self.at];
        let (Data::Answers(answers), Some(ask)) = (data, &task.asks) else {
            return Flow::Stay;
        };
        // A list that could not be read is no empty list: the task fails instead of skipping.
        if let Some(why) = answers.failed {
            let run = match &ask.options {
                Options::From(shell) => shell.clone(),
                _ => task.script.clone(),
            };
            let step = ctx.step(&t(&task.title), false, run);
            return self.fell(Failure::new(&step, why), ctx);
        }
        if answers.options.is_empty() {
            crate::info!("{}: nothing to choose from", task.title);
            return self.next(Mark::Skipped, ctx);
        }
        Flow::Push(Box::new(QuestionPage::ask(ask, answers, ctx)))
    }

    /// Goes on where the task's question was answered. The leave page answers nothing.
    fn resumed(&mut self, ctx: &mut Ctx) -> Flow {
        match ctx.answered.take() {
            None => Flow::Stay,
            Some(true) => self.step(ctx),
            Some(false) => {
                crate::info!("{}: skipped", self.steps[self.at].title);
                self.next(Mark::Skipped, ctx)
            }
        }
    }

    fn note(&self, _: &Ctx) -> Option<String> {
        Some(tf(
            "{{at}} of {{of}}",
            &[
                ("at", &(self.at + 1).min(self.steps.len())),
                ("of", &self.steps.len()),
            ],
        ))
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
        let task = self.steps.get(self.at);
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
