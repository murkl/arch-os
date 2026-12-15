//! Run page: every task with a mark, filled from the top, and on tab the running task, the
//! command it runs and the output since, also logged. A task's question or report interrupts the
//! list, and the page ends on the outcome and next rows.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::confirm::YesNoPage;
use super::question::{self, QuestionPage};
use crate::i18n::{t, tf};
use crate::script::{self, Event, Failure, Session};
use crate::spec::Task;
use crate::ui::detail::{Act, Detail, outcome};
use crate::ui::draw::{cut, put, wrap};
use crate::ui::list::Lead;
use crate::ui::{Ctx, Data, Does, Flow, Key, Nav, Page, Tone};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Pending,
    Ran,
    Skipped,
    Broken,
}

/// Progress of the current task: question, confirmation, run, done.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Ask,
    Confirm,
    Run,
    Done,
}

/// Page this page pushed, which tells what resuming means.
#[derive(Clone, Copy, PartialEq)]
enum Pushed {
    None,
    Ask,
    Confirm,
}

/// Failed run: the failure with the module's text for it, or stopped by the leave page.
enum End {
    Failed(Option<String>, Failure),
    Stopped,
}

/// Pause before the outcome takes keys, so keys typed while waiting do not dismiss it.
const SETTLE: Duration = Duration::from_millis(618);
/// Display time of a simulated task, long enough to read its row.
const SIMULATED: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(1)
};
/// Lines the text view keeps: more than any console has rows, however they wrap.
const KEPT: usize = 1000;

/// The answers and the task's texts, translated.
fn task_env(task: &Task, ctx: &Ctx) -> Vec<(String, String)> {
    let mut env = ctx.env();
    env.extend(
        task.texts
            .iter()
            .map(|(name, text)| (name.clone(), t(text))),
    );
    env
}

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
    pushed: Pushed,
    session: Option<Session>,
    /// Inhibits shutdown and sleep while the tasks run.
    hold: Option<script::Hold>,
    section: Section,
    /// Shows the text view instead of the list.
    text: bool,
    /// Tasks allowed to fail, with their failure.
    optional: Vec<(&'static Task, Option<Failure>)>,
    started: Instant,
    /// Outcome with the module's report text on success, end time and duration.
    end: Option<(Result<Option<String>, End>, Instant, Duration)>,
    /// End time of a simulated task.
    simulated: Option<Instant>,
    result: Detail,
    /// Answers saved and the first step due.
    began: bool,
    kick: bool,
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
            pushed: Pushed::None,
            session: None,
            hold: None,
            section: Section::default(),
            text: false,
            optional: Vec::new(),
            started: Instant::now(),
            end: None,
            simulated: None,
            result: Detail::default(),
            began: false,
            kick: false,
        }
    }

    fn task(&self) -> &'static Task {
        self.steps[self.at]
    }

    /// Advances the current task phase by phase until something runs or asks.
    fn step(&mut self, ctx: &mut Ctx) -> Flow {
        loop {
            if self.at >= self.steps.len() {
                return self.finish(Ok(()), ctx);
            }
            let task = self.task();
            match self.phase {
                Phase::Ask => {
                    self.phase = Phase::Confirm;
                    if let Some(ask) = &task.asks {
                        ctx.spawn(question::answers(question::Which::Ask(ask), ctx));
                        return Flow::Stay;
                    }
                }
                Phase::Confirm => {
                    self.phase = Phase::Run;
                    if let Some(confirm) = &task.confirm {
                        self.pushed = Pushed::Confirm;
                        // No like every confirm, yes once a `yes_after` task has run.
                        let yes = self.follows(task);
                        return Flow::Push(Box::new(YesNoPage::ask(
                            format!("confirm {}", task.id),
                            &ctx.expand(&t(confirm)),
                            yes,
                        )));
                    }
                }
                Phase::Run => return self.start(ctx),
                Phase::Done => self.advance(),
            }
        }
    }

    /// A `yes_after` task ran earlier in this run.
    fn follows(&self, task: &Task) -> bool {
        self.steps[..self.at]
            .iter()
            .zip(&self.marks)
            .any(|(t, m)| *m == Mark::Ran && task.yes_after.contains(&t.id))
    }

    fn advance(&mut self) {
        self.at += 1;
        self.phase = Phase::Ask;
    }

    /// Runs the current task in the background, or only shows it briefly on a dry run.
    fn start(&mut self, ctx: &mut Ctx) -> Flow {
        let task = self.task();
        ctx.trace.line("task", &task.id);
        self.section = Section {
            title: t(&task.title),
            ..Section::default()
        };
        if ctx.store.dry_run() {
            crate::info!("{}: simulated", task.title);
            self.simulated = Some(Instant::now() + SIMULATED);
            return Flow::Stay;
        }
        crate::info!("{}", task.title);
        let step = ctx.step(&t(&task.title), false, task.script());
        match script::start(step, &task_env(task, ctx), ctx.run_sink()) {
            Ok(session) => {
                self.session = Some(session);
                Flow::Stay
            }
            Err(e) => {
                let f = Failure::new(&ctx.step(&t(&task.title), false, task.script()), e);
                self.fell(f, ctx)
            }
        }
    }

    /// A task allowed to fail is noted and passed. Any other ends the run.
    fn fell(&mut self, f: Failure, ctx: &mut Ctx) -> Flow {
        let task = self.task();
        if !task.allow_failure {
            let said = crate::ui::told(ctx.module, &task.errors, &f).map(|w| ctx.expand(&w));
            return self.finish(Err(End::Failed(said, f)), ctx);
        }
        crate::warn!("{}: {f}", task.title);
        self.marks[self.at] = Mark::Broken;
        self.optional.push((task, Some(f)));
        self.advance();
        self.step(ctx)
    }

    fn finish(&mut self, result: Result<(), End>, ctx: &mut Ctx) -> Flow {
        let took = self.started.elapsed();
        match &result {
            Ok(()) => crate::info!("run: ok"),
            Err(End::Failed(_, f)) => crate::error!("run: failed: {f}"),
            Err(End::Stopped) => crate::warn!("run: stopped"),
        }
        // Expanded before the answers it may name are forgotten.
        let result = result.map(|()| ctx.module.report.as_ref().map(|r| ctx.expand(&t(r))));
        self.end = Some((result, Instant::now(), took));
        self.session = None;
        self.simulated = None;
        self.hold = None;
        self.text = false;
        // Typed inputs are forgotten right after the run, success or not.
        ctx.store.forget();
        Flow::Stay
    }

    fn settled(&self) -> bool {
        self.end
            .as_ref()
            .is_some_and(|(_, at, _)| at.elapsed() >= SETTLE)
    }

    fn way(&self) -> Option<Way> {
        match &self.end {
            Some((Ok(_), ..)) => Some(Way::Leave),
            Some((Err(End::Failed(None, _)), ..)) => Some(Way::Ask),
            Some((Err(_), ..)) => Some(Way::Back),
            None => None,
        }
    }

    /// Failures the run went past, with the module's text for a chosen status.
    fn failures(&self, ctx: &Ctx) -> Vec<(String, Option<String>, Failure)> {
        self.optional
            .iter()
            .filter_map(|(task, f)| {
                let f = f.clone()?;
                let said = crate::ui::told(ctx.module, &task.errors, &f).map(|w| ctx.expand(&w));
                Some((t(&task.title), said, f))
            })
            .collect()
    }

    fn clock(d: Duration) -> String {
        let secs = d.as_secs();
        if secs >= 3600 {
            format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
        } else {
            format!("{:02}:{:02}", secs / 60, secs % 60)
        }
    }

    /// Outcome and next rows, each optional.
    fn draw_end(&mut self, area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        let Some((result, _, took)) = &self.end else {
            return;
        };
        let (words, failure, facts, mut acts) = match result {
            Ok(report) => {
                let mut acts = Vec::new();
                let failures = self.failures(ctx);
                if !failures.is_empty() {
                    let count = failures.len().to_string();
                    let mut act = Act::new(t("Failed optional tasks"), move |_| {
                        Flow::Push(Box::new(super::results::ResultsPage::new(failures.clone())))
                    })
                    .does(Does::Open);
                    act.note = Some((count, Tone::Warn));
                    acts.push(act);
                }
                for action in ctx.rows(&ctx.module.on.success) {
                    acts.push(
                        Act::new(t(&action.title), move |ctx: &mut Ctx| {
                            super::action::open(ctx, action)
                        })
                        .describe(t(&action.description)),
                    );
                }
                acts.push(
                    Act::new(t("Continue"), |ctx: &mut Ctx| onward(Way::Leave, ctx))
                        .does(Does::Continue),
                );
                (
                    report.clone().unwrap_or_else(|| t("Done")),
                    None,
                    vec![(t("Duration"), RunPage::clock(*took))],
                    acts,
                )
            }
            Err(End::Failed(Some(said), f)) => (
                said.clone(),
                Some(f),
                Vec::new(),
                vec![Act::new(t("Back"), |ctx| onward(Way::Back, ctx)).does(Does::Back)],
            ),
            Err(End::Failed(None, f)) => (
                t("Failed"),
                Some(f),
                Vec::new(),
                vec![
                    Act::new(t("Back to the dashboard"), |ctx| onward(Way::Ask, ctx))
                        .does(Does::Back),
                ],
            ),
            Err(End::Stopped) => (
                t("Stopped"),
                None,
                self.steps
                    .get(self.at)
                    .map(|task| (t("Task"), t(&task.title)))
                    .into_iter()
                    .collect(),
                vec![Act::new(t("Back"), |ctx| onward(Way::Back, ctx)).does(Does::Back)],
            ),
        };
        // The log stands above the row that leaves, as on every result page.
        if let Some(log) = super::log::row(failure) {
            acts.insert(acts.len() - 1, log);
        }
        let last = acts.len() - 1;
        let fresh = self.result.body.is_empty();
        self.result.stopped = Some(result.is_err());
        self.result.set(outcome(&words, failure, facts), acts);
        if fresh {
            // Opens on the last row, so no action is chosen by an enter meant for the page before.
            self.result.focus(last);
        }
        self.result.draw(area, buf, ctx);
    }

    /// Tasks with their marks, scrolled to the cursor.
    fn draw_list(&self, area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        let s = &ctx.style;
        let running = self.end.is_none() && self.at < self.steps.len();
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
            let (lead, style) = match self.marks[i] {
                Mark::Ran => (Lead::Glyph(s.glyphs.ok, Tone::Accent), s.tone(Tone::Muted)),
                Mark::Skipped => (Lead::Glyph(s.glyphs.skip, Tone::Muted), s.tone(Tone::Muted)),
                Mark::Broken => (Lead::Glyph(s.glyphs.fail, Tone::Error), s.tone(Tone::Muted)),
                Mark::Pending if i == self.at && running => {
                    (Lead::Glyph(s.spinner(), Tone::Accent), s.bold(Tone::Normal))
                }
                Mark::Pending => (Lead::None, s.tone(Tone::Muted)),
            };
            if let Lead::Glyph(glyph, tone) = lead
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

/// Where back leads after the run, as the last row does.
#[derive(Clone, Copy)]
enum Way {
    /// Success: the leave page, or quit.
    Leave,
    /// Stopped run: the dashboard.
    Back,
    /// Failed run: the dashboard after a question, since the failure shows only on this page.
    Ask,
}

fn onward(way: Way, ctx: &mut Ctx) -> Flow {
    match way {
        Way::Leave if ctx.leaves() => {
            Flow::Push(Box::new(super::leave::LeavePage::new(ctx, false, false)))
        }
        Way::Leave => Flow::Quit,
        Way::Back => Flow::Home,
        Way::Ask => Flow::Push(Box::new(YesNoPage::home())),
    }
}

impl Page for RunPage {
    /// The run goes on by itself.
    fn unattended(&mut self, _: &mut Ctx) -> Result<Flow, String> {
        Ok(Flow::Stay)
    }

    fn finished(&self, _: &Ctx) -> Option<Result<String, String>> {
        if !self.settled() {
            return None;
        }
        let (result, _, took) = self.end.as_ref()?;
        Some(match result {
            Ok(report) => {
                let mut lines = report.iter().cloned().collect::<Vec<_>>();
                lines.push(format!("{} {}", t("Duration"), RunPage::clock(*took)));
                let failed = self.optional.iter().filter(|(_, f)| f.is_some()).count();
                if failed > 0 {
                    lines.push(format!("{} {failed}", t("Failed optional tasks")));
                }
                Ok(lines.join("\n"))
            }
            Err(End::Failed(Some(said), _)) => Err(said.clone()),
            Err(End::Failed(None, f)) => Err(format!("{}\n{f}", t("Failed"))),
            Err(End::Stopped) => Err(t("Stopped")),
        })
    }

    fn id(&self, _: &Ctx) -> String {
        match &self.end {
            None => "run",
            Some((Ok(_), ..)) => "run done",
            Some((Err(End::Stopped), ..)) => "run stopped",
            Some((Err(_), ..)) => "run failed",
        }
        .into()
    }

    fn title(&self) -> String {
        match &self.end {
            None => String::new(),
            // One word for every outcome. The page names the outcome.
            Some(_) => t("Result"),
        }
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        if self.at == 0
            && self.phase == Phase::Ask
            && self.pushed == Pushed::None
            && self.session.is_none()
            && self.end.is_none()
            && self.simulated.is_none()
            && self.marks.iter().all(|m| *m == Mark::Pending)
            && !self.began
        {
            self.began = true;
            // Saves all answers first, so a task copying the file hands on exactly these.
            ctx.save();
            // Tests inhibit nothing on the machine they run on.
            if !ctx.store.dry_run() && !cfg!(test) {
                self.hold = script::hold(&ctx.product_title(), &t(&ctx.module.title));
            }
            self.kick = true;
        }
        if self.end.is_some() {
            self.draw_end(area, buf, ctx);
            return;
        }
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
                &[("time", &RunPage::clock(self.started.elapsed()))],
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
        if self.end.is_none() {
            let view = if self.text {
                Does::Compact
            } else {
                Does::Details
            };
            return vec![("tab", view), ("esc", Does::Stop)];
        }
        if !self.settled() {
            return Vec::new();
        }
        let mut hints = self.result.hints();
        hints.extend(self.result.back_hint(false));
        hints
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        let nav = key.nav(false);
        let way_out = matches!(nav, Some(Nav::Back | Nav::Quit));
        // Killing a half-finished package transaction is worse than waiting, so only leaving works
        // while a task runs.
        if self.end.is_none() {
            if key == Key::Tab {
                self.text = !self.text;
            }
            return if way_out { Flow::Ignored } else { Flow::Stay };
        }
        if !self.settled() {
            return Flow::Stay;
        }
        // Back acts as the last row, never returning to the questions still behind the run.
        if nav == Some(Nav::Back)
            && let Some(way) = self.way()
        {
            return onward(way, ctx);
        }
        match self.result.key(key, ctx) {
            Flow::Ignored if way_out => Flow::Ignored,
            Flow::Ignored => Flow::Stay,
            flow => flow,
        }
    }

    fn run(&mut self, event: Event, ctx: &mut Ctx) -> Flow {
        if self.end.is_some() {
            return Flow::Stay;
        }
        match event {
            Event::Line(line) => {
                self.section.keep(line);
                Flow::Stay
            }
            Event::Drawn(line) => {
                self.section.drawing = Some(line);
                Flow::Stay
            }
            Event::Exit(result) => {
                self.session = None;
                let task = self.task();
                match self.phase {
                    Phase::Run => match result {
                        Ok(()) => {
                            self.marks[self.at] = Mark::Ran;
                            if task.allow_failure {
                                self.optional.push((task, None));
                            }
                            self.phase = Phase::Done;
                            self.step(ctx)
                        }
                        Err(f) => self.fell(f, ctx),
                    },
                    _ => Flow::Stay,
                }
            }
        }
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        let Data::Answers(answers) = data else {
            return Flow::Stay;
        };
        if self.end.is_some() {
            return Flow::Stay;
        }
        let task = self.task();
        let Some(ask) = &task.asks else {
            return Flow::Stay;
        };
        // A list that could not be read is no empty list: the task fails instead of skipping.
        if let Some(why) = answers.failed {
            let step = ctx.step(
                &t(&task.title),
                false,
                ask.options_from.clone().unwrap_or_else(|| task.script()),
            );
            return self.fell(Failure::new(&step, why), ctx);
        }
        if answers.options.is_empty() {
            crate::info!("{}: nothing to choose from", task.title);
            self.marks[self.at] = Mark::Skipped;
            self.advance();
            return self.step(ctx);
        }
        self.pushed = Pushed::Ask;
        Flow::Push(Box::new(QuestionPage::ask(ask, answers)))
    }

    fn tick(&mut self, ctx: &mut Ctx) -> Flow {
        if self.end.is_some() {
            return Flow::Stay;
        }
        if self.kick {
            self.kick = false;
            return self.step(ctx);
        }
        if let Some(until) = self.simulated
            && Instant::now() >= until
        {
            self.simulated = None;
            self.marks[self.at] = Mark::Ran;
            self.phase = Phase::Done;
            return self.step(ctx);
        }
        Flow::Stay
    }

    fn resumed(&mut self, ctx: &mut Ctx) -> Flow {
        let pushed = std::mem::replace(&mut self.pushed, Pushed::None);
        if self.end.is_some() {
            return Flow::Stay;
        }
        match pushed {
            Pushed::None => Flow::Stay,
            Pushed::Ask => {
                let task = self.task();
                let name = task
                    .asks
                    .as_ref()
                    .map(|a| a.name.as_str())
                    .unwrap_or_default();
                // Unanswered, as an unattended run leaves it, skips the task.
                if ctx.store.get(name).is_empty() {
                    crate::info!("{}: skipped", task.title);
                    self.marks[self.at] = Mark::Skipped;
                    self.advance();
                    return self.step(ctx);
                }
                crate::info!("{name}: {}", ctx.store.get(name));
                self.step(ctx)
            }
            Pushed::Confirm => {
                if ctx.answered.take() == Some(true) {
                    return self.start(ctx);
                }
                crate::info!("{}: declined", self.task().title);
                self.marks[self.at] = Mark::Skipped;
                self.advance();
                self.step(ctx)
            }
        }
    }

    fn note(&self, _: &Ctx) -> Option<String> {
        if self.end.is_some() {
            return None;
        }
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
        self.end.is_none()
    }

    fn running(&self) -> bool {
        self.end.is_none()
    }

    /// Ends the run in place. Later task events, answers and ticks do not advance it.
    fn stop(&mut self, ctx: &mut Ctx) -> Option<Session> {
        if self.end.is_some() {
            return None;
        }
        let session = self.session.take();
        self.finish(Err(End::Stopped), ctx);
        session
    }

    fn animating(&self, _: &Ctx) -> bool {
        self.end.is_none() || !self.settled()
    }
}
