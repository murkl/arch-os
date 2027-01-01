//! Question page: a list for a setting with options, else a text box, with the description above
//! and the error below. Shared by the opening, the dashboard and actions.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::Then;
use super::message::{Act, MessagePage};
use crate::i18n::t;
use crate::script::{Ending, Failure};
use crate::spec::{self, Filter, Kind, Options, Setting};
use crate::store::label;
use crate::ui::draw::{paragraph, put, wrap};
use crate::ui::input::Input;
use crate::ui::list::{List, Picked, Row};
use crate::ui::{Ctx, Data, Does, Flow, Key, Page, Tone};

/// Options and a suggestion, read off the drawing thread, since a command's list can take a
/// moment.
pub struct Answers {
    pub options: Vec<(String, String)>,
    pub prefill: String,
    /// How reading the options failed, which an empty list does not tell.
    pub failed: Option<Ending>,
}

/// Reader for the page's background job.
fn answers(s: &'static Setting, ctx: &Ctx) -> impl FnOnce() -> Answers + Send + 'static {
    let env = ctx.env();
    let name = &s.name;
    move || {
        let mut failed = None;
        let options = match (s.kind, &s.options) {
            (Kind::Bool, _) => vec![
                (spec::TRUE.into(), label(spec::TRUE)),
                (spec::FALSE.into(), label(spec::FALSE)),
            ],
            (_, Options::From(shell)) => match crate::script::lines(shell, &env) {
                Ok(lines) => lines
                    .into_iter()
                    .map(|l| match l.split_once('\t') {
                        Some((v, label)) => (v.trim().to_string(), label.trim().to_string()),
                        None => (l.trim().to_string(), label(l.trim())),
                    })
                    .collect(),
                Err(e) => {
                    crate::warn!("options for {name}: {}", e.stderr);
                    failed = Some(e);
                    Vec::new()
                }
            },
            (_, Options::Listed(list)) => {
                list.iter().map(|(v, name)| (v.clone(), t(name))).collect()
            }
            (_, Options::None) => Vec::new(),
        };
        let prefill = match &s.prefill {
            Some(shell) => crate::script::run(shell, &env).unwrap_or_else(|e| {
                crate::warn!("prefill for {name}: {e}");
                String::new()
            }),
            None => String::new(),
        };
        Answers {
            options,
            prefill,
            failed,
        }
    }
}

/// An option, or the row that opens the text box.
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Value(String),
    Own,
}

pub struct QuestionPage {
    setting: &'static Setting,
    then: Then,
    list: Option<List<Choice>>,
    input: Option<Input>,
    problem: Option<String>,
    /// The answer where it is none of the list's options, for the custom entry's box.
    own: String,
}

impl QuestionPage {
    pub fn setting(setting: &'static Setting, then: Then) -> QuestionPage {
        QuestionPage {
            setting,
            then,
            list: None,
            input: None,
            problem: None,
            own: String::new(),
        }
    }

    /// A list on the current answer or the suggestion, or a text box holding it.
    fn arrange(&mut self, answers: Answers, ctx: &Ctx) {
        let s = self.setting;
        let mut current = ctx.store.get(&s.name).to_string();
        // An invalid answer is why the question is asked again, so the error shows at once. A list
        // then opens on its suggestion, a box keeps its text. Options that could not be read say
        // why, instead of leaving a box that looks intended.
        let turned = (!current.is_empty())
            .then(|| ctx.store.invalid(s, &current))
            .flatten();
        if let Some(why) = turned
            .as_ref()
            .or(answers.failed.as_ref().map(|e| &e.stderr))
        {
            self.problem = Some(why.clone());
        }
        if current.is_empty() || (turned.is_some() && !answers.options.is_empty()) {
            current = answers.prefill.clone();
        }
        if answers.options.is_empty() {
            let mut input = Input::new(&t(&s.title));
            input.text = current;
            self.input = Some(input);
            return;
        }
        let mut rows: Vec<Row<Choice>> = answers
            .options
            .iter()
            .map(|(v, l)| Row::new(Choice::Value(v.clone()), l.clone()))
            .collect();
        if s.kind == Kind::OpenList {
            rows.push(Row::new(Choice::Own, format!("+ {}", t("Custom entry"))));
        }
        let mut list = List::filterable(rows);
        if s.kind == Kind::OpenList
            && !current.is_empty()
            && !answers.options.iter().any(|(v, _)| *v == current)
        {
            list.focus(&Choice::Own);
            self.own = current;
        } else {
            list.focus(&Choice::Value(current));
        }
        if s.filter() == Filter::Open {
            list.open_filter();
        }
        self.list = Some(list);
    }

    /// The end of a start whose next question has no answers to offer.
    fn unasked(&self, ending: Ending, ctx: &mut Ctx) -> Flow {
        let title = t(&self.setting.title);
        let f = Failure::new("", &ctx.module.script(), ending);
        let said = ctx.told(&Default::default(), &f);
        ctx.store.forget();
        Flow::Replace(Box::new(MessagePage::result(
            title,
            &said.unwrap_or_else(|| t("Failed")),
            Some(&f),
            Vec::new(),
            vec![Act::new(t("Back"), |_| Flow::Home).does(Does::Back)],
        )))
    }

    fn commit(&mut self, value: String, ctx: &mut Ctx) -> Flow {
        let s = self.setting;
        if let Some(why) = ctx.store.invalid(s, &value) {
            self.problem = Some(why);
            return Flow::Stay;
        }
        ctx.store.set(&s.name, &value);
        crate::info!("{}: {value}", s.name);
        // Applied before the next page, as the console keymap must hold for the next key.
        let _ = ctx.apply(s);
        ctx.save();
        super::after(&self.then, ctx)
    }
}

impl Page for QuestionPage {
    fn title(&self) -> String {
        t(&self.setting.title)
    }

    fn opened(&mut self, ctx: &mut Ctx) -> Flow {
        let answers = answers(self.setting, ctx);
        ctx.spawn(move || Data::Answers(answers()));
        Flow::Stay
    }

    fn draw(&mut self, area: Rect, buf: &mut Buffer, ctx: &mut Ctx) {
        let s = ctx.style;
        let mut y = area.y;
        let description = t(&self.setting.description);
        if !description.is_empty() {
            // On a page too short for both, the box or list keeps the last row.
            let text = Rect::new(area.x, area.y, area.width, area.height.saturating_sub(2));
            y = paragraph(buf, text, y, &description, s.tone(Tone::Muted)) + 1;
        }
        let problem_rows = self
            .problem
            .as_ref()
            .map_or(0, |p| wrap(p, usize::from(area.width)).len().max(2) as u16);
        let room = Rect::new(
            area.x,
            y,
            area.width,
            area.bottom().saturating_sub(y + problem_rows),
        );
        if room.height == 0 {
            return;
        }
        if let Some(input) = &self.input {
            input.draw(buf, room.x, room.y, room.width, ctx);
        } else if let Some(list) = &mut self.list {
            list.draw(room, buf, ctx);
        } else {
            put(buf, room.x, room.y, s.spinner(), 2, s.tone(Tone::Accent));
        }
        if let Some(problem) = &self.problem {
            paragraph(
                buf,
                area,
                area.bottom().saturating_sub(problem_rows),
                problem,
                s.tone(Tone::Error),
            );
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<(&'static str, Does)> {
        if self.input.is_some() {
            let esc = if self.list.is_some() {
                Does::Return
            } else {
                Does::Back
            };
            return vec![("⏎", Does::Use), ("esc", esc)];
        }
        let typing = self.list.as_ref().is_some_and(|l| l.typing());
        let mut h = vec![("↑↓", Does::Choose), ("⏎", Does::Use)];
        if typing {
            h.push((
                "esc",
                if self.setting.filter() == Filter::Open {
                    Does::Back
                } else {
                    Does::CloseFilter
                },
            ));
        } else {
            h.push(("f", Does::Filter));
            h.push(("esc", Does::Back));
        }
        h
    }

    fn key(&mut self, key: Key, ctx: &mut Ctx) -> Flow {
        if let Some(input) = self.input.as_mut() {
            match key {
                Key::Enter => {
                    let value = input.text.trim().to_string();
                    return self.commit(value, ctx);
                }
                // Esc in a box opened from a list returns to the list instead of leaving the page.
                Key::Esc if self.list.is_some() => {
                    self.input = None;
                    self.problem = None;
                    return Flow::Stay;
                }
                Key::Esc => return Flow::Ignored,
                k => {
                    if !input.key(k) {
                        return Flow::Ignored;
                    }
                    self.problem = None;
                    return Flow::Stay;
                }
            }
        }
        let Some(list) = self.list.as_mut() else {
            return match key {
                Key::Esc | Key::Ctrl('c') => Flow::Ignored,
                _ => Flow::Stay,
            };
        };
        // A filter box open from the start has nothing to close, so esc leaves the question.
        if key == Key::Esc && list.typing() && self.setting.filter() == Filter::Open {
            return Flow::Ignored;
        }
        match list.key(key) {
            Picked::Open(Choice::Own) => {
                self.problem = None;
                let mut input = Input::new(&t(&self.setting.title));
                input.text = self.own.clone();
                self.input = Some(input);
                Flow::Stay
            }
            Picked::Open(Choice::Value(value)) => self.commit(value, ctx),
            Picked::Used => Flow::Stay,
            Picked::Ignored => Flow::Ignored,
        }
    }

    fn data(&mut self, data: Data, ctx: &mut Ctx) -> Flow {
        let Data::Answers(mut answers) = data else {
            return Flow::Stay;
        };
        if !self.setting.kept()
            && let Some(ending) = answers.failed.take()
        {
            return self.unasked(ending, ctx);
        }
        self.arrange(answers, ctx);
        Flow::Stay
    }

    /// Asked again, so an answer of this run no longer counts when the person goes further back.
    fn resumed(&mut self, ctx: &mut Ctx) -> Flow {
        if !self.setting.kept() {
            ctx.store.set(&self.setting.name, "");
        }
        Flow::Stay
    }

    fn typing(&self) -> bool {
        self.input.is_some() || self.list.as_ref().is_some_and(|l| l.typing())
    }

    fn animating(&self, _: &Ctx) -> bool {
        self.list.is_none() && self.input.is_none()
    }

    fn note(&self, ctx: &Ctx) -> Option<String> {
        match self.then {
            Then::Opening => super::counter(ctx),
            _ => None,
        }
    }

    fn root(&self) -> bool {
        matches!(self.then, Then::Opening | Then::Start)
    }
}
