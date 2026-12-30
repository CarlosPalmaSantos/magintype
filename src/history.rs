//! Results kept in ~/.local/share/magintype/history.jsonl, one JSON object per line.

use crate::data::dir;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};

#[derive(Serialize, Deserialize, Clone)]
pub struct Record {
    /// Seconds since the Unix epoch.
    pub at: u64,
    /// For example "time 30" or "words 25".
    pub mode: String,
    pub language: String,
    pub wpm: f64,
    pub raw: f64,
    pub accuracy: f64,
    pub consistency: f64,
    pub seconds: f64,
}

fn path() -> PathBuf {
    dir("XDG_DATA_HOME", ".local/share").join("history.jsonl")
}

pub fn read() -> Vec<Record> {
    fs::read_to_string(path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn append(record: &Record) -> std::io::Result<()> {
    let path = path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", serde_json::to_string(record)?)
}

/// Best WPM for a mode and language.
pub fn best(records: &[Record], mode: &str, language: &str) -> Option<f64> {
    records
        .iter()
        .filter(|r| r.mode == mode && r.language == language)
        .map(|r| r.wpm)
        .reduce(f64::max)
}

/// Mean WPM of the last ten tests of a mode and language.
pub fn recent_average(records: &[Record], mode: &str, language: &str) -> Option<f64> {
    let last: Vec<f64> = records
        .iter()
        .rev()
        .filter(|r| r.mode == mode && r.language == language)
        .take(10)
        .map(|r| r.wpm)
        .collect();
    (!last.is_empty()).then(|| last.iter().sum::<f64>() / last.len() as f64)
}

pub fn summary(records: &[Record]) -> String {
    if records.is_empty() {
        return "No tests yet.".into();
    }
    let mut groups: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for r in records {
        *groups
            .entry((r.mode.as_str(), r.language.as_str()))
            .or_default() += 1;
    }
    let mut out = format!(
        "{:<14} {:<14} {:>5} {:>7} {:>9}\n",
        "mode", "language", "tests", "best", "last 10"
    );
    for ((mode, language), tests) in groups {
        out += &format!(
            "{mode:<14} {language:<14} {tests:>5} {:>7.1} {:>9.1}\n",
            best(records, mode, language).unwrap_or_default(),
            recent_average(records, mode, language).unwrap_or_default(),
        );
    }
    let total: f64 = records.iter().map(|r| r.seconds).sum();
    out + &format!(
        "\ntests: {} · minutes typing: {:.1}",
        records.len(),
        total / 60.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(wpm: f64) -> Record {
        Record {
            at: 0,
            mode: "time 30".into(),
            language: "english".into(),
            wpm,
            raw: wpm,
            accuracy: 100.0,
            consistency: 100.0,
            seconds: 30.0,
        }
    }

    #[test]
    fn best_and_average() {
        let all = [record(40.0), record(60.0)];
        assert_eq!(best(&all, "time 30", "english"), Some(60.0));
        assert_eq!(recent_average(&all, "time 30", "english"), Some(50.0));
        assert_eq!(best(&all, "time 60", "english"), None);
    }
}
