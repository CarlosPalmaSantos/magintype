//! Screen state, keys and drawing. Only ANSI colours, so the terminal theme applies.

use crate::data::{self, Origin, Quote};
use crate::engine::Test;
use crate::history::{self, Record};
use ratatui::{
    crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Alignment, Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    symbols,
    text::{Line, Span},
    widgets::{Axis, Chart, Dataset, GraphType, Paragraph},
    DefaultTerminal, Frame,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TIMES: [usize; 4] = [15, 30, 60, 120];
const COUNTS: [usize; 4] = [10, 25, 50, 100];
pub const LENGTHS: [&str; 5] = ["all", "short", "medium", "long", "thicc"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Time,
    Words,
    Quote,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub time: usize,
    pub words: usize,
    pub quote: usize,
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Time,
            time: 30,
            words: 25,
            quote: 0,
            language: "english".into(),
        }
    }
}

impl Settings {
    fn path() -> std::path::PathBuf {
        data::dir("XDG_CONFIG_HOME", ".config").join("config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .filter(|s| data::valid_language(&s.language) && s.quote < LENGTHS.len())
            .unwrap_or_default()
    }

    fn save(&self) {
        let path = Self::path();
        // Losing the last-used settings is not worth interrupting a test for.
        if let (Some(parent), Ok(json)) = (path.parent(), serde_json::to_string(self)) {
            let _ = std::fs::create_dir_all(parent).and_then(|_| std::fs::write(&path, json));
        }
    }

    fn label(&self) -> String {
        match self.mode {
            Mode::Time => format!("time {}", self.time),
            Mode::Words => format!("words {}", self.words),
            Mode::Quote => format!("quote {}", LENGTHS[self.quote]),
        }
    }

    /// Moves to the previous or next value of the current mode.
    fn step(&mut self, forward: bool) {
        fn next(all: &[usize], now: usize, forward: bool) -> usize {
            let n = all.len();
            let i = all.iter().position(|&v| v == now).unwrap_or(0);
            all[(i + if forward { 1 } else { n - 1 }) % n]
        }
        match self.mode {
            Mode::Time => self.time = next(&TIMES, self.time, forward),
            Mode::Words => self.words = next(&COUNTS, self.words, forward),
            Mode::Quote => self.quote = next(&[0, 1, 2, 3, 4], self.quote, forward),
        }
    }

    fn step_mode(&mut self, forward: bool) {
        let all = [Mode::Time, Mode::Words, Mode::Quote];
        let i = all.iter().position(|&m| m == self.mode).unwrap_or(0);
        self.mode = all[(i + if forward { 1 } else { 2 }) % 3];
    }
}

/// Monkeytype's quote length groups.
fn fits(length: usize, chars: usize) -> bool {
    match length {
        1 => chars <= 100,
        2 => (101..=300).contains(&chars),
        3 => (301..=600).contains(&chars),
        4 => chars > 600,
        _ => true,
    }
}

fn random_words(pool: &[String], n: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(n);
    while out.len() < n {
        let word = &pool[fastrand::usize(..pool.len())];
        if pool.len() < 2 || out.last() != Some(word) {
            out.push(word.clone());
        }
    }
    out
}

struct Outcome {
    record: Record,
    previous_best: Option<f64>,
    average: Option<f64>,
    warning: Option<String>,
    shown: Instant,
}

/// The language list, moved through like a Vim buffer.
struct Picker {
    all: Vec<String>,
    filter: String,
    /// True while the `/` search line is being typed.
    searching: bool,
    selected: usize,
    /// A first `g` was pressed.
    g: bool,
    error: Option<String>,
}

impl Picker {
    fn new(all: Vec<String>, current: &str) -> Self {
        let selected = all.iter().position(|l| l == current).unwrap_or(0);
        Picker { all, filter: String::new(), searching: false, selected, g: false, error: None }
    }

    fn matches(&self) -> Vec<&String> {
        self.all.iter().filter(|l| l.contains(&self.filter)).collect()
    }

    fn go(&mut self, to: isize) {
        let last = self.matches().len().saturating_sub(1);
        self.selected = to.clamp(0, last as isize) as usize;
    }

    /// Handles a key. Returns whether the list stays open, and the language if one was chosen.
    fn key(&mut self, code: KeyCode, ctrl: bool) -> (bool, Option<String>) {
        let here = self.selected as isize;
        let g = std::mem::take(&mut self.g);
        self.error = None;
        match code {
            KeyCode::Down => self.go(here + 1),
            KeyCode::Up => self.go(here - 1),
            KeyCode::Char('n' | 'j') if ctrl => self.go(here + 1),
            KeyCode::Char('p' | 'k') if ctrl => self.go(here - 1),
            KeyCode::Char('d') if ctrl => self.go(here + 10),
            KeyCode::Char('u') if ctrl && !self.searching => self.go(here - 10),
            KeyCode::Enter if self.searching => self.searching = false,
            KeyCode::Enter => return (false, self.matches().get(self.selected).map(|l| l.to_string())),
            KeyCode::Esc if self.searching || !self.filter.is_empty() => {
                self.searching = false;
                self.filter.clear();
                self.selected = 0;
            }
            KeyCode::Esc => return (false, None),
            KeyCode::Char('u') if ctrl => {
                self.filter.clear();
                self.selected = 0;
            }
            KeyCode::Backspace if self.searching => {
                self.filter.pop();
                self.selected = 0;
            }
            KeyCode::Char(c) if self.searching && !ctrl => {
                self.filter.push(c.to_ascii_lowercase());
                self.selected = 0;
            }
            KeyCode::Char('j') => self.go(here + 1),
            KeyCode::Char('k') => self.go(here - 1),
            KeyCode::Char('G') => self.go(isize::MAX),
            KeyCode::Char('g') if g => self.go(0),
            KeyCode::Char('g') => self.g = true,
            KeyCode::Char('/') => {
                self.searching = true;
                self.filter.clear();
                self.selected = 0;
            }
            KeyCode::Char('q') => return (false, None),
            _ => {}
        }
        (true, None)
    }
}

pub struct App {
    settings: Settings,
    offline: bool,
    words: Option<(Vec<String>, Origin)>,
    quotes: Option<(Vec<Quote>, Origin)>,
    /// The text of the running test, kept so it can be repeated.
    text: Vec<String>,
    source: String,
    test: Test,
    outcome: Option<Outcome>,
    error: Option<String>,
    repeated: bool,
    /// Vim's normal mode: letters are commands, not typing.
    normal: bool,
    picker: Option<Picker>,
}

impl App {
    pub fn new(settings: Settings, offline: bool) -> Self {
        App {
            settings,
            offline,
            words: None,
            quotes: None,
            text: Vec::new(),
            source: String::new(),
            test: Test::new(Vec::new(), None),
            outcome: None,
            error: None,
            repeated: false,
            normal: false,
            picker: None,
        }
    }

    fn new_text(&mut self) -> Result<(), String> {
        let language = &self.settings.language;
        self.source.clear();
        if self.settings.mode == Mode::Quote {
            if self.quotes.is_none() {
                self.quotes = Some(data::quotes(language, self.offline)?);
            }
            let (quotes, _) = self.quotes.as_ref().expect("just loaded");
            let matching: Vec<&Quote> = quotes
                .iter()
                .filter(|q| fits(self.settings.quote, q.text.chars().count()))
                .collect();
            if matching.is_empty() {
                return Err(format!(
                    "no {} quotes available",
                    LENGTHS[self.settings.quote]
                ));
            }
            let quote = matching[fastrand::usize(..matching.len())];
            self.text = data::quote_words(&quote.text);
            self.source = quote.source.clone();
        } else {
            if self.words.is_none() {
                self.words = Some(data::words(language, self.offline)?);
            }
            let (pool, _) = self.words.as_ref().expect("just loaded");
            let n = if self.settings.mode == Mode::Words {
                self.settings.words
            } else {
                100
            };
            self.text = random_words(pool, n);
        }
        Ok(())
    }

    fn start(&mut self, repeat: bool) {
        self.error = None;
        self.outcome = None;
        self.repeated = repeat && !self.text.is_empty();
        if !self.repeated {
            if let Err(e) = self.new_text() {
                self.text.clear();
                self.error = Some(e);
            }
        }
        let limit = (self.settings.mode == Mode::Time)
            .then(|| Duration::from_secs(self.settings.time as u64));
        self.test = Test::new(self.text.clone(), limit);
    }

    /// Redraws first so a slow download does not look like a freeze.
    fn restart(&mut self, terminal: &mut DefaultTerminal, repeat: bool) -> std::io::Result<()> {
        let needs_load = match self.settings.mode {
            Mode::Quote => self.quotes.is_none(),
            _ => self.words.is_none(),
        };
        if needs_load && !self.offline {
            terminal.draw(|f| {
                let area = middle(f.area(), 1);
                f.render_widget(
                    Paragraph::new("loading…").alignment(Alignment::Center),
                    area,
                );
            })?;
        }
        self.start(repeat);
        // Keys pressed while loading belong to no test.
        while event::poll(Duration::ZERO)? {
            event::read()?;
        }
        Ok(())
    }

    fn finish(&mut self) {
        let now = Instant::now();
        let t = &self.test;
        let record = Record {
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            mode: self.settings.label(),
            language: self.settings.language.clone(),
            wpm: t.wpm(now),
            raw: t.raw_wpm(now),
            accuracy: t.accuracy(),
            consistency: t.consistency(),
            seconds: t.elapsed(now).as_secs_f64(),
        };
        let past = history::read();
        let previous_best = history::best(&past, &record.mode, &record.language);
        let average = history::recent_average(&past, &record.mode, &record.language);
        // A repeated text is memorised, and an idle run is noise: neither is saved.
        let warning = if self.repeated {
            Some("repeated text: not saved".into())
        } else if record.wpm <= 0.0 {
            Some("no correct words: not saved".into())
        } else {
            history::append(&record)
                .err()
                .map(|e| format!("could not save: {e}"))
        };
        self.outcome = Some(Outcome {
            record,
            previous_best,
            average,
            warning,
            shown: now,
        });
    }

    pub fn run(mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        self.restart(terminal, false)?;
        loop {
            self.test.tick(Instant::now());
            if self.test.finished.is_some() && self.outcome.is_none() {
                self.finish();
            }
            // Time mode never runs out of words.
            if self.settings.mode == Mode::Time && self.test.words.len() < self.test.current() + 50
            {
                if let Some((pool, _)) = &self.words {
                    let more = random_words(pool, 50);
                    self.text.extend(more.iter().cloned());
                    self.test.push_words(more);
                }
            }
            terminal.draw(|f| self.draw(f))?;
            if !event::poll(Duration::from_millis(100))? {
                continue;
            }
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            if !self.key(key, terminal)? {
                return Ok(());
            }
        }
    }

    /// Returns false to quit.
    fn key(&mut self, key: KeyEvent, terminal: &mut DefaultTerminal) -> std::io::Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if ctrl && key.code == KeyCode::Char('c') {
            return Ok(false);
        }
        if let Some(picker) = &mut self.picker {
            let (open, chosen) = picker.key(key.code, ctrl);
            if let Some(language) = chosen {
                self.choose_language(language, terminal)?;
            } else if !open {
                self.picker = None;
            }
            return Ok(true);
        }
        let result = self.outcome.is_some();
        // Wait a second so someone still typing does not skip past the result.
        if self.outcome.as_ref().is_some_and(|o| o.shown.elapsed().as_secs() < 1) {
            return Ok(true);
        }
        let idle = !self.test.started() || result;
        let command = self.normal || result;
        match key.code {
            KeyCode::Esc => {
                if !idle {
                    self.restart(terminal, false)?;
                }
                self.normal = true;
            }
            KeyCode::Tab | KeyCode::Enter => {
                // Leaving the result screen goes straight back to typing.
                if result || key.code == KeyCode::Enter {
                    self.normal = false;
                }
                if result || key.code == KeyCode::Tab || !idle {
                    self.restart(terminal, false)?;
                }
            }
            KeyCode::Left if idle => self.change(terminal, |s| s.step(false))?,
            KeyCode::Right if idle => self.change(terminal, |s| s.step(true))?,
            KeyCode::Up if idle => self.change(terminal, |s| s.step_mode(false))?,
            KeyCode::Down if idle => self.change(terminal, |s| s.step_mode(true))?,
            KeyCode::Char(c) if command && !ctrl => match c {
                'h' => self.change(terminal, |s| s.step(false))?,
                'l' => self.change(terminal, |s| s.step(true))?,
                'k' => self.change(terminal, |s| s.step_mode(false))?,
                'j' => self.change(terminal, |s| s.step_mode(true))?,
                'L' => {
                    let all = data::languages(self.offline);
                    self.picker = Some(Picker::new(all, &self.settings.language));
                }
                'i' | 'a' => {
                    self.normal = false;
                    if result {
                        self.restart(terminal, false)?;
                    }
                }
                'n' => {
                    self.restart(terminal, false)?;
                    self.normal = true;
                }
                'r' => {
                    self.restart(terminal, true)?;
                    self.normal = false;
                }
                'q' => return Ok(false),
                _ => {}
            },
            // Ctrl+Backspace arrives as Ctrl+H in many terminals.
            KeyCode::Char('w' | 'h' | 'u') if ctrl => self.test.backspace(true),
            KeyCode::Backspace if !command => self.test.backspace(ctrl || alt),
            // AltGr can show up as Ctrl+Alt, and is needed for some layouts.
            KeyCode::Char(c) if !command && (!ctrl || alt) => {
                self.test.type_char(c, Instant::now())
            }
            _ => {}
        }
        Ok(true)
    }

    /// Changes a setting and starts over, staying in normal mode.
    fn change(
        &mut self,
        terminal: &mut DefaultTerminal,
        edit: impl FnOnce(&mut Settings),
    ) -> std::io::Result<()> {
        edit(&mut self.settings);
        self.settings.save();
        self.normal = true;
        self.restart(terminal, false)
    }

    /// Switches language only if its words can be loaded.
    fn choose_language(
        &mut self,
        language: String,
        terminal: &mut DefaultTerminal,
    ) -> std::io::Result<()> {
        match data::words(&language, self.offline) {
            Ok(words) => {
                self.words = Some(words);
                self.quotes = None;
                self.picker = None;
                self.change(terminal, |s| s.language = language)?;
            }
            Err(e) => {
                if let Some(picker) = &mut self.picker {
                    picker.error = Some(e);
                }
            }
        }
        Ok(())
    }

    fn draw_picker(&self, frame: &mut Frame, area: Rect, picker: &Picker) {
        let [title, list, status] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1), Constraint::Length(2)])
                .areas(area);
        let center = |p: Paragraph<'static>| p.alignment(Alignment::Center);
        frame.render_widget(center(Paragraph::new("language").style(accent())), title);
        let matches = picker.matches();
        let height = list.height as usize;
        let first = picker
            .selected
            .saturating_sub(height / 2)
            .min(matches.len().saturating_sub(height));
        let rows: Vec<Line> = matches
            .iter()
            .enumerate()
            .skip(first)
            .take(height)
            .map(|(i, name)| {
                if i == picker.selected {
                    Line::styled(format!("> {name} <"), accent().add_modifier(Modifier::BOLD))
                } else {
                    Line::raw(name.to_string())
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(rows).alignment(Alignment::Center), list);
        let line = match &picker.error {
            Some(e) => Line::styled(e.clone(), Style::new().fg(Color::Red)),
            None if picker.searching || !picker.filter.is_empty() => {
                Line::raw(format!("/{}  ({} found)", picker.filter, matches.len()))
            }
            None => Line::raw(""),
        };
        let p = Paragraph::new(line).alignment(Alignment::Center).wrap(Default::default());
        frame.render_widget(p, status);
    }

    fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        if area.width < 20 || area.height < 8 {
            frame.render_widget(Paragraph::new("terminal too small"), area);
            return;
        }
        let [top, body, bottom] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);
        frame.render_widget(
            Paragraph::new(self.header()).alignment(Alignment::Center),
            top,
        );
        let help = if self.picker.is_some() {
            "j/k move · gg/G ends · ^d/^u page · / search · enter pick · q back"
        } else if self.outcome.is_some() {
            "i next · r repeat · j/k mode · h/l length · L language · q quit"
        } else if self.normal {
            "NORMAL · j/k mode · h/l length · L language · i type · n new · q quit"
        } else if self.test.started() {
            "tab restart · esc normal mode"
        } else {
            "type to start · esc normal mode (hjkl, language) · tab new text"
        };
        frame.render_widget(
            Paragraph::new(help)
                .style(dim())
                .alignment(Alignment::Center),
            bottom,
        );
        if let Some(picker) = &self.picker {
            self.draw_picker(frame, body, picker);
        } else if let Some(e) = &self.error {
            let p = Paragraph::new(e.as_str())
                .style(Style::new().fg(Color::Red))
                .alignment(Alignment::Center)
                .wrap(Default::default());
            frame.render_widget(p, middle(body, 3));
        } else if let Some(outcome) = &self.outcome {
            self.draw_result(frame, body, outcome);
        } else {
            self.draw_test(frame, body);
        }
    }

    fn header(&self) -> Line<'static> {
        let mut spans = Vec::new();
        for (mode, name) in [
            (Mode::Time, "time"),
            (Mode::Words, "words"),
            (Mode::Quote, "quote"),
        ] {
            let style = if mode == self.settings.mode {
                accent()
            } else {
                dim()
            };
            spans.push(Span::styled(name, style));
            spans.push(Span::raw("  "));
        }
        let value = self.settings.label();
        let value = value.split(' ').nth(1).unwrap_or_default().to_string();
        let origin = match self.settings.mode {
            Mode::Quote => self.quotes.as_ref().map(|q| q.1),
            _ => self.words.as_ref().map(|w| w.1),
        };
        spans.push(Span::styled("│ ", dim()));
        spans.push(Span::styled(value, accent()));
        let mut info = format!(" │ {}", self.settings.language);
        if let Some(origin) = origin {
            info += &format!(" ({})", origin.label());
        }
        if self.offline {
            info += " · offline";
        }
        spans.push(Span::styled(info, dim()));
        Line::from(spans)
    }

    fn draw_test(&self, frame: &mut Frame, area: Rect) {
        let width = (area.width.saturating_sub(4)).min(76);
        let column = Rect {
            x: area.x + (area.width - width) / 2,
            width,
            ..middle(area, 5)
        };
        let now = Instant::now();
        let t = &self.test;
        let status = match t.limit {
            Some(limit) => {
                let left = limit.saturating_sub(t.elapsed(now));
                format!("{}", left.as_secs_f64().ceil() as u64)
            }
            None => format!("{}/{}", t.current() + 1, t.words.len()),
        };
        let mut status = vec![Span::styled(status, accent())];
        if t.elapsed(now) >= Duration::from_secs(1) {
            status.push(Span::styled(format!("   {:.0} wpm", t.wpm(now)), dim()));
        }
        frame.render_widget(Paragraph::new(Line::from(status)), column);

        // Wrap whole words, then show the line being typed with one before it.
        let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
        let (mut used, mut current_line) = (0, 0);
        for (i, word) in t.words.iter().enumerate() {
            let typed = t.typed.get(i).map_or(&[][..], Vec::as_slice);
            let len = cells(if typed.len() > word.len() { typed } else { word });
            let line = lines.last_mut().expect("never empty");
            if !line.is_empty() && used + 1 + len > width as usize {
                if lines.len() > current_line + 3 {
                    break;
                }
                lines.push(Vec::new());
                used = 0;
            }
            used += len + usize::from(used > 0);
            lines.last_mut().expect("never empty").push(i);
            if i == t.current() {
                current_line = lines.len() - 1;
            }
        }
        let first = current_line.saturating_sub(1);
        let mut cursor = None;
        let mut rows = Vec::new();
        for (row, line) in lines.iter().skip(first).take(3).enumerate() {
            let mut spans = Vec::new();
            let mut x = 0;
            for (n, &i) in line.iter().enumerate() {
                if n > 0 {
                    spans.push(Span::raw(" "));
                    x += 1;
                }
                if i == t.current() {
                    cursor = Some((x + cells(&t.typed[i]), row));
                }
                let word = &t.words[i];
                let typed = t.typed.get(i).map_or(&[][..], Vec::as_slice);
                let wrong_word = i < t.current() && typed != word.as_slice();
                for j in 0..word.len().max(typed.len()) {
                    let (c, mut style) = match (word.get(j), typed.get(j)) {
                        (Some(&w), Some(&c)) if w == c => (w, Style::new()),
                        (Some(&w), Some(_)) => (w, Style::new().fg(Color::Red)),
                        (Some(&w), None) => (w, dim()),
                        (None, Some(&c)) => {
                            (c, Style::new().fg(Color::Red).add_modifier(Modifier::DIM))
                        }
                        (None, None) => unreachable!(),
                    };
                    if wrong_word {
                        style = style.add_modifier(Modifier::UNDERLINED);
                    }
                    x += cells(&[c]);
                    spans.push(Span::styled(c.to_string(), style));
                }
            }
            rows.push(Line::from(spans));
        }
        let text = Rect {
            y: column.y + 2,
            height: column.height.saturating_sub(2),
            ..column
        };
        frame.render_widget(Paragraph::new(rows), text);
        if let Some((x, row)) = cursor {
            let position = Position::new(text.x + (x as u16).min(width), text.y + row as u16);
            if text.contains(position) {
                frame.set_cursor_position(position);
            }
        }
    }

    fn draw_result(&self, frame: &mut Frame, area: Rect, outcome: &Outcome) {
        let width = area.width.min(76);
        let area = Rect {
            x: area.x + (area.width - width) / 2,
            width,
            ..middle(area, 18)
        };
        let [summary, chart] =
            Layout::vertical([Constraint::Length(7), Constraint::Min(0)]).areas(area);
        let r = &outcome.record;
        let c = self.test.chars();
        let best = match outcome.previous_best {
            Some(best) if r.wpm > best && outcome.warning.is_none() => {
                Span::styled(format!("new personal best! (was {best:.1})"), accent())
            }
            Some(best) => Span::styled(format!("personal best {best:.1}"), dim()),
            None => Span::styled("first test with these settings", dim()),
        };
        let average = outcome
            .average
            .map_or(String::new(), |a| format!(" · last 10 average {a:.1}"));
        let mut lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{:.0} wpm", r.wpm),
                    accent().add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("   {:.1}% accuracy", r.accuracy)),
            ]),
            Line::from(format!(
                "raw {:.0} · consistency {:.0}% · {:.1}s",
                r.raw, r.consistency, r.seconds
            )),
            Line::from(format!(
                "characters {}/{}/{}/{} (correct/wrong/extra/missed)",
                c.correct, c.incorrect, c.extra, c.missed
            )),
            Line::from(vec![best, Span::styled(average, dim())]),
        ];
        if !self.source.is_empty() {
            lines.push(Line::styled(format!("— {}", self.source), dim()));
        }
        if let Some(w) = &outcome.warning {
            lines.push(Line::styled(w.clone(), Style::new().fg(Color::Red)));
        }
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), summary);

        let points: Vec<(f64, f64)> = self
            .test
            .history
            .iter()
            .enumerate()
            .map(|(i, &w)| ((i + 1) as f64, w))
            .collect();
        if points.len() < 2 || chart.height < 5 {
            return;
        }
        let end = points.len() as f64;
        let top = (points.iter().fold(10.0_f64, |m, p| m.max(p.1)) / 10.0).ceil() * 10.0;
        let data = Dataset::default()
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(Color::Yellow))
            .data(&points);
        let axis = |low: f64, high: f64| {
            Axis::default()
                .style(dim())
                .bounds([low, high])
                .labels([format!("{low:.0}"), format!("{high:.0}")])
        };
        frame.render_widget(
            Chart::new(vec![data])
                .x_axis(axis(1.0, end))
                .y_axis(axis(0.0, top)),
            chart,
        );
    }
}

/// Width on screen.
fn cells(chars: &[char]) -> usize {
    Span::raw(chars.iter().collect::<String>()).width()
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

fn accent() -> Style {
    Style::new().fg(Color::Yellow)
}

/// A horizontal band of the given height in the middle of `area`.
fn middle(area: Rect, height: u16) -> Rect {
    let height = height.min(area.height);
    Rect {
        y: area.y + (area.height - height) / 2,
        height,
        ..area
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn screen(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    fn app(mode: Mode) -> App {
        let mut app = App::new(
            Settings {
                mode,
                ..Settings::default()
            },
            true,
        );
        app.words = Some((vec!["alpha".into(), "beta".into()], Origin::BuiltIn));
        app.quotes = Some((
            vec![Quote {
                text: "one two".into(),
                source: "me".into(),
            }],
            Origin::Cache,
        ));
        app.start(false);
        app
    }

    #[test]
    fn draws_every_mode_at_any_size() {
        for mode in [Mode::Time, Mode::Words, Mode::Quote] {
            let app = app(mode);
            for (w, h) in [(1, 1), (20, 8), (80, 24), (300, 90)] {
                screen(&app, w, h);
            }
        }
        assert!(screen(&app(Mode::Quote), 80, 24).contains("one two"));
    }

    #[test]
    fn picker_moves_and_searches_like_vim() {
        let all = ["english", "french", "german", "spanish"].map(String::from).to_vec();
        let mut p = Picker::new(all, "english");
        p.key(KeyCode::Char('G'), false);
        assert_eq!(p.selected, 3);
        p.key(KeyCode::Char('g'), false);
        p.key(KeyCode::Char('g'), false);
        p.key(KeyCode::Char('j'), false);
        assert_eq!(p.key(KeyCode::Enter, false).1.as_deref(), Some("french"));
        for code in [KeyCode::Char('/'), KeyCode::Char('s'), KeyCode::Char('p'), KeyCode::Enter] {
            p.key(code, false);
        }
        assert_eq!(p.key(KeyCode::Enter, false).1.as_deref(), Some("spanish"));
        p.key(KeyCode::Esc, false);
        assert!(!p.key(KeyCode::Char('q'), false).0);
    }

    #[test]
    fn settings_cycle_both_ways() {
        let mut s = Settings::default();
        s.step(false);
        assert_eq!(s.label(), "time 15");
        s.step(false);
        assert_eq!(s.label(), "time 120");
        s.step_mode(false);
        assert_eq!(s.mode, Mode::Quote);
    }
}
