//! Words and quotes: downloaded from Monkeytype, cached, with a small built-in fallback.

use serde::Deserialize;
use std::{fs, path::PathBuf, time::Duration};

const BASE: &str =
    "https://raw.githubusercontent.com/monkeytypegame/monkeytype/master/frontend/static";
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const BUILTIN_EN: &str = "the be of and a to in he have it that for they with as not on she at by \
this we you do but from or which one would all will there say who make when can more if no man out \
other so what time up go about than into could state only new year some take come these know see use \
get like then first any work now may such give over think most even find day also after way many must \
look before great back through long where much should well people down own just because good each \
those feel seem how high too place little world very still nation hand old life tell write become \
here show house both between need mean call develop under last right move thing general school never \
same another begin while number part turn real leave might want point form off child few small since \
against ask late home interest large person end open public follow during present without again hold \
govern around possible head consider word program problem however lead system set order eye plan run \
keep face fact group play stand increase early course change help line";

const BUILTIN_ES: &str = "de la que el en y a los se del las un por con no una su para es al lo como \
mas o pero sus le ha me si sin sobre este ya entre cuando todo esta ser son dos también fue había era \
muy años hasta desde está mi porque qué sólo han yo hay vez puede todos así nos ni parte tiene él uno \
donde bien tiempo mismo ese ahora cada e vida otro después te otros aunque esa eso hace otra gobierno \
tan durante siempre día tanto ella tres sí dijo sido gran país según menos mundo año antes estado \
contra sino forma caso nada hacer general estaba poco estos presidente mayor ante unos les algo hacia \
casa ellos ayer hecho primera mucho mientras además quien momento millones esto";

/// Short sentences written for this program.
const BUILTIN_QUOTES: &[&str] = &[
    "Practice a little every day and your hands will learn what your head already knows.",
    "Speed comes from accuracy, and accuracy comes from slowing down until each key feels certain.",
    "The terminal is quiet, the cursor is waiting, and there is nothing left to do but type.",
    "A good habit is built one short session at a time, long before anyone notices the result.",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Origin {
    Online,
    Cache,
    BuiltIn,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Online => "downloaded",
            Origin::Cache => "cached",
            Origin::BuiltIn => "built-in",
        }
    }
}

#[derive(Deserialize)]
struct WordFile {
    words: Vec<String>,
}

#[derive(Deserialize)]
struct QuoteFile {
    quotes: Vec<Quote>,
}

#[derive(Deserialize, Clone)]
pub struct Quote {
    pub text: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Copy)]
pub enum Kind {
    Words,
    Quotes,
}

/// Language names end up in URLs and file names, so keep them plain.
pub fn valid_language(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn dir(xdg: &str, fallback: &str) -> PathBuf {
    std::env::var_os(xdg)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
        .join("magintype")
}

/// Path below Monkeytype's static folder. Quotes are per base language (english_1k -> english).
fn remote_path(kind: Kind, language: &str) -> String {
    match kind {
        Kind::Words => format!("languages/{language}.json"),
        Kind::Quotes => format!(
            "quotes/{}.json",
            language.split('_').next().unwrap_or(language)
        ),
    }
}

fn parses(kind: Kind, json: &str) -> bool {
    match kind {
        Kind::Words => serde_json::from_str::<WordFile>(json).is_ok_and(|f| !f.words.is_empty()),
        Kind::Quotes => serde_json::from_str::<QuoteFile>(json).is_ok_and(|f| !f.quotes.is_empty()),
    }
}

fn download(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())
}

/// Downloads one file into the cache, replacing what is there.
pub fn fetch(kind: Kind, language: &str) -> Result<String, String> {
    let path = remote_path(kind, language);
    let json = download(&format!("{BASE}/{path}"))?;
    if !parses(kind, &json) {
        return Err(format!("unexpected content in {path}"));
    }
    let file = dir("XDG_CACHE_HOME", ".cache").join(&path);
    // A failed cache write only costs another download next time.
    if let Some(parent) = file.parent() {
        let tmp = file.with_extension("tmp");
        let _ = fs::create_dir_all(parent)
            .and_then(|_| fs::write(&tmp, &json))
            .and_then(|_| fs::rename(&tmp, &file));
    }
    Ok(json)
}

/// Fresh cache, else download, else stale cache. `None` means only the built-in data is left.
fn load(kind: Kind, language: &str, offline: bool) -> Option<(String, Origin)> {
    let file = dir("XDG_CACHE_HOME", ".cache").join(remote_path(kind, language));
    let cached = fs::read_to_string(&file).ok().filter(|j| parses(kind, j));
    let fresh = fs::metadata(&file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < MAX_AGE));

    if !offline && !(fresh && cached.is_some()) {
        if let Ok(json) = fetch(kind, language) {
            return Some((json, Origin::Online));
        }
    }
    cached.map(|j| (j, Origin::Cache))
}

const LIST_URL: &str =
    "https://api.github.com/repos/monkeytypegame/monkeytype/contents/frontend/static/languages";

/// Language names from GitHub's listing of the word list folder.
fn parse_list(json: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Entry {
        name: String,
    }
    serde_json::from_str::<Vec<Entry>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| e.name.strip_suffix(".json").map(String::from))
        .filter(|name| valid_language(name) && !name.starts_with('_'))
        .collect()
}

/// Every language that can be picked: what is already here, plus Monkeytype's list when known.
pub fn languages(offline: bool) -> Vec<String> {
    let cache = dir("XDG_CACHE_HOME", ".cache");
    let file = cache.join("language-list.json");
    let fresh = fs::metadata(&file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < MAX_AGE));
    let mut list = fs::read_to_string(&file).map(|j| parse_list(&j)).unwrap_or_default();
    if !offline && !(fresh && !list.is_empty()) {
        if let Ok(json) = download(LIST_URL) {
            let downloaded = parse_list(&json);
            if !downloaded.is_empty() {
                let _ = fs::create_dir_all(&cache).and_then(|_| fs::write(&file, &json));
                list = downloaded;
            }
        }
    }
    // Offline, only offer what can actually be loaded.
    let mut local: Vec<String> = fs::read_dir(cache.join("languages"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".json").map(String::from))
        .collect();
    local.extend(["english".into(), "spanish".into()]);
    if offline {
        list = local;
    } else {
        list.extend(local);
    }
    list.sort();
    list.dedup();
    list
}

fn split(list: &str) -> Vec<String> {
    list.split_whitespace().map(String::from).collect()
}

pub fn words(language: &str, offline: bool) -> Result<(Vec<String>, Origin), String> {
    if let Some((json, origin)) = load(Kind::Words, language, offline) {
        let file: WordFile = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        return Ok((file.words, origin));
    }
    match language {
        "english" => Ok((split(BUILTIN_EN), Origin::BuiltIn)),
        "spanish" => Ok((split(BUILTIN_ES), Origin::BuiltIn)),
        _ => Err(format!(
            "no word list for '{language}': connect once, or run `magintype download {language}`"
        )),
    }
}

pub fn quotes(language: &str, offline: bool) -> Result<(Vec<Quote>, Origin), String> {
    if let Some((json, origin)) = load(Kind::Quotes, language, offline) {
        let file: QuoteFile = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        return Ok((file.quotes, origin));
    }
    if language.starts_with("english") {
        let quotes = BUILTIN_QUOTES
            .iter()
            .map(|t| Quote {
                text: t.to_string(),
                source: "magintype".into(),
            })
            .collect();
        return Ok((quotes, Origin::BuiltIn));
    }
    Err(format!(
        "no quotes for '{language}': Monkeytype may have none, or they are not downloaded yet"
    ))
}

/// Splits a quote into words, swapping typographic characters for ones a keyboard has.
pub fn quote_words(text: &str) -> Vec<String> {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{2018}' | '\u{2019}' => plain.push('\''),
            '\u{201c}' | '\u{201d}' => plain.push('"'),
            '\u{2013}' | '\u{2014}' => plain.push('-'),
            '\u{2026}' => plain.push_str("..."),
            c => plain.push(c),
        }
    }
    split(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_like_languages() {
        assert!(valid_language("english_1k"));
        assert!(!valid_language("../etc"));
        assert!(!valid_language(""));
    }

    #[test]
    fn quotes_use_base_language() {
        assert_eq!(
            remote_path(Kind::Quotes, "english_1k"),
            "quotes/english.json"
        );
        assert_eq!(
            remote_path(Kind::Words, "english_1k"),
            "languages/english_1k.json"
        );
    }

    #[test]
    fn language_list_keeps_usable_names() {
        let json = r#"[{"name":"french.json"},{"name":"_list.json"},{"name":"code_c++.json"},{"name":"x.ts"}]"#;
        assert_eq!(parse_list(json), ["french"]);
    }

    #[test]
    fn quote_text_becomes_typeable() {
        assert_eq!(quote_words("It\u{2019}s\nso\u{2026}"), ["It's", "so..."]);
    }
}
