//! One typing test: what was typed, and the numbers that come out of it.

use std::time::{Duration, Instant};

const MAX_EXTRA: usize = 20;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Chars {
    pub correct: usize,
    pub incorrect: usize,
    pub extra: usize,
    pub missed: usize,
}

pub struct Test {
    pub words: Vec<Vec<char>>,
    /// One entry per word reached; the last one is being typed.
    pub typed: Vec<Vec<char>>,
    pub limit: Option<Duration>,
    pub finished: Option<Duration>,
    started: Option<Instant>,
    keys: usize,
    good_keys: usize,
    /// Characters typed during each second.
    pub per_second: Vec<usize>,
    /// Net WPM at the end of each second.
    pub history: Vec<f64>,
}

impl Test {
    pub fn new(words: Vec<String>, limit: Option<Duration>) -> Self {
        Test {
            words: words.iter().map(|w| w.chars().collect()).collect(),
            typed: vec![Vec::new()],
            limit,
            finished: None,
            started: None,
            keys: 0,
            good_keys: 0,
            per_second: Vec::new(),
            history: Vec::new(),
        }
    }

    pub fn push_words(&mut self, words: impl IntoIterator<Item = String>) {
        self.words
            .extend(words.into_iter().map(|w| w.chars().collect()));
    }

    pub fn started(&self) -> bool {
        self.started.is_some()
    }

    pub fn current(&self) -> usize {
        self.typed.len() - 1
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        self.finished.unwrap_or_else(|| {
            self.started
                .map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
        })
    }

    /// Records finished seconds and ends a timed test. Call often.
    pub fn tick(&mut self, now: Instant) {
        if self.finished.is_some() || self.started.is_none() {
            return;
        }
        let mut elapsed = self.elapsed(now);
        if let Some(limit) = self.limit {
            elapsed = elapsed.min(limit);
        }
        while (self.history.len() as u64) < elapsed.as_secs() {
            let secs = (self.history.len() + 1) as f64;
            self.history.push(wpm(self.net_chars(), secs));
        }
        if self.limit.is_some_and(|l| elapsed >= l) {
            self.finished = Some(elapsed);
        }
    }

    fn count_key(&mut self, good: bool, now: Instant) {
        let second = self.elapsed(now).as_secs() as usize;
        if self.per_second.len() <= second {
            self.per_second.resize(second + 1, 0);
        }
        self.per_second[second] += 1;
        self.keys += 1;
        self.good_keys += good as usize;
    }

    pub fn type_char(&mut self, c: char, now: Instant) {
        self.tick(now);
        let i = self.current();
        // No words means the text failed to load.
        if self.finished.is_some() || i >= self.words.len() {
            return;
        }
        if c == ' ' {
            if self.typed[i].is_empty() {
                return;
            }
            self.count_key(self.typed[i] == self.words[i], now);
            if i + 1 == self.words.len() {
                self.finish(now);
            } else {
                self.typed.push(Vec::new());
            }
            return;
        }
        self.started.get_or_insert(now);
        let pos = self.typed[i].len();
        if pos >= self.words[i].len() + MAX_EXTRA {
            return;
        }
        self.count_key(self.words[i].get(pos) == Some(&c), now);
        self.typed[i].push(c);
        // Untimed tests end as soon as the last word is right.
        if self.limit.is_none() && i + 1 == self.words.len() && self.typed[i] == self.words[i] {
            self.finish(now);
        }
    }

    fn finish(&mut self, now: Instant) {
        self.finished = Some(self.elapsed(now));
    }

    /// Like Monkeytype, you can only go back to a word that has a mistake.
    pub fn backspace(&mut self, whole_word: bool) {
        if self.finished.is_some() {
            return;
        }
        let i = self.current();
        if self.typed[i].is_empty() {
            if i == 0 || self.typed[i - 1] == self.words[i - 1] {
                return;
            }
            self.typed.pop();
            if !whole_word {
                return;
            }
        }
        let word = self
            .typed
            .last_mut()
            .expect("there is always a current word");
        if whole_word {
            word.clear();
        } else {
            word.pop();
        }
    }

    /// Characters that count for WPM: fully correct words and their spaces,
    /// plus a correct beginning of the word in progress.
    fn net_chars(&self) -> usize {
        let last = self.current();
        self.typed
            .iter()
            .zip(&self.words)
            .enumerate()
            .map(|(i, (typed, word))| {
                if typed == word {
                    word.len() + usize::from(i < last)
                } else if i == last && word.starts_with(typed) {
                    typed.len()
                } else {
                    0
                }
            })
            .sum()
    }

    pub fn chars(&self) -> Chars {
        let mut out = Chars::default();
        for (i, (typed, word)) in self.typed.iter().zip(&self.words).enumerate() {
            for (j, c) in typed.iter().enumerate() {
                match word.get(j) {
                    Some(w) if w == c => out.correct += 1,
                    Some(_) => out.incorrect += 1,
                    None => out.extra += 1,
                }
            }
            if i < self.current() {
                out.missed += word.len().saturating_sub(typed.len());
            }
        }
        out
    }

    pub fn wpm(&self, now: Instant) -> f64 {
        wpm(self.net_chars(), self.elapsed(now).as_secs_f64())
    }

    pub fn raw_wpm(&self, now: Instant) -> f64 {
        let c = self.chars();
        let spaces = self.current();
        wpm(
            c.correct + c.incorrect + c.extra + spaces,
            self.elapsed(now).as_secs_f64(),
        )
    }

    pub fn accuracy(&self) -> f64 {
        if self.keys == 0 {
            100.0
        } else {
            100.0 * self.good_keys as f64 / self.keys as f64
        }
    }

    /// Monkeytype's consistency: how even the per-second speed was, 0 to 100.
    pub fn consistency(&self) -> f64 {
        let whole = self.history.len().min(self.per_second.len());
        let samples = &self.per_second[..whole];
        if samples.len() < 2 {
            return 100.0;
        }
        let n = samples.len() as f64;
        let mean = samples.iter().sum::<usize>() as f64 / n;
        if mean == 0.0 {
            return 0.0;
        }
        let var = samples
            .iter()
            .map(|&s| (s as f64 - mean).powi(2))
            .sum::<f64>()
            / n;
        let cov = var.sqrt() / mean;
        100.0 * (1.0 - (cov + cov.powi(3) / 3.0 + cov.powi(5) / 5.0).tanh())
    }
}

fn wpm(chars: usize, secs: f64) -> f64 {
    if secs <= 0.0 {
        0.0
    } else {
        chars as f64 / 5.0 * 60.0 / secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(words: &str, limit: Option<u64>) -> Test {
        Test::new(
            words.split(' ').map(String::from).collect(),
            limit.map(Duration::from_secs),
        )
    }

    fn type_all(t: &mut Test, text: &str, now: Instant) {
        text.chars().for_each(|c| t.type_char(c, now));
    }

    #[test]
    fn perfect_run_scores_words_and_spaces() {
        let start = Instant::now();
        let mut t = test("hello world", None);
        type_all(&mut t, "hello worl", start);
        t.type_char('d', start + Duration::from_secs(6));
        // 11 characters in 6 s = 22 wpm
        assert_eq!(t.finished, Some(Duration::from_secs(6)));
        assert!((t.wpm(start) - 22.0).abs() < 1e-9);
        assert_eq!(t.accuracy(), 100.0);
    }

    #[test]
    fn mistakes_count_against_accuracy_and_wpm() {
        let now = Instant::now();
        let mut t = test("cat dog", None);
        type_all(&mut t, "cxtt do", now);
        assert_eq!(
            t.chars(),
            Chars {
                correct: 4,
                incorrect: 1,
                extra: 1,
                missed: 0
            }
        );
        assert_eq!(t.net_chars(), 2);
        assert!(t.accuracy() < 100.0);
    }

    #[test]
    fn backspace_returns_only_to_wrong_words() {
        let now = Instant::now();
        let mut t = test("one two three", None);
        type_all(&mut t, "one ", now);
        t.backspace(false);
        assert_eq!(t.current(), 1);
        type_all(&mut t, "tw ", now);
        t.backspace(false);
        assert_eq!(t.current(), 1);
        assert_eq!(t.typed[1], ['t', 'w']);
        t.backspace(true);
        assert!(t.typed[1].is_empty());
    }

    #[test]
    fn typing_without_a_text_does_nothing() {
        let mut t = Test::new(Vec::new(), None);
        t.type_char('a', Instant::now());
        t.backspace(false);
        assert!(!t.started());
    }

    #[test]
    fn timed_test_stops_at_the_limit() {
        let start = Instant::now();
        let mut t = test("a b c d", Some(15));
        t.type_char('a', start);
        t.tick(start + Duration::from_secs(20));
        assert_eq!(t.finished, Some(Duration::from_secs(15)));
        assert_eq!(t.history.len(), 15);
        t.type_char(' ', start + Duration::from_secs(21));
        assert_eq!(t.current(), 0);
    }
}
