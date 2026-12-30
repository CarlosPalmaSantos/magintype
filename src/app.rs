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
        let idle = !self.test.started() || self.outcome.is_some();
        match key.code {
            KeyCode::Char('c') if ctrl => return Ok(false),
            KeyCode::Esc => {
                // Esc leaves a running test first, then the program.
                if idle {
                    return Ok(false);
                }
                self.restart(terminal, false)?;
            }
            KeyCode::Tab | KeyCode::Enter => self.restart(terminal, false)?,
            KeyCode::Left | KeyCode::Right if idle => {
                self.settings.step(key.code == KeyCode::Right);
                self.settings.save();
                self.restart(terminal, false)?;
            }
            KeyCode::Up | KeyCode::Down if idle => {
                self.settings.step_mode(key.code == KeyCode::Down);
                self.settings.save();
                self.restart(terminal, false)?;
            }
            // Wait a second so someone still typing does not skip past the result.
            KeyCode::Char('r')
                if self
                    .outcome
                    .as_ref()
                    .is_some_and(|o| o.shown.elapsed().as_secs() >= 1) =>
            {
                self.restart(terminal, true)?
            }
            // Ctrl+Backspace arrives as Ctrl+H in many terminals.
            KeyCode::Char('w' | 'h') if ctrl => self.test.backspace(true),
            KeyCode::Backspace => self.test.backspace(ctrl || alt),
            // AltGr can show up as Ctrl+Alt, and is needed for some layouts.
            KeyCode::Char(c) if self.outcome.is_none() && (!ctrl || alt) => {
                self.test.type_char(c, Instant::now())
            }
            _ => {}
        }
        Ok(true)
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
        let help = match (&self.outcome, self.test.started()) {
            (Some(_), _) => "tab next · r repeat · ←→ ↑↓ settings · esc quit",
            (None, true) => "tab/esc restart · ctrl+c quit",
            (None, false) => "type to start · ↑↓ mode · ←→ length · tab new text · esc quit",
        };
        frame.render_widget(
            Paragraph::new(help)
                .style(dim())
                .alignment(Alignment::Center),
            bottom,
        );
        if let Some(e) = &self.error {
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
            let len = word.len().max(t.typed.get(i).map_or(0, Vec::len));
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
                    cursor = Some((x + t.typed[i].len(), row));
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
                    spans.push(Span::styled(c.to_string(), style));
                    x += 1;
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
