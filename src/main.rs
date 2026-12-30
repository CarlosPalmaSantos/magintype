mod app;
mod data;
mod engine;
mod history;

use app::{App, Mode, Settings, LENGTHS};
use data::Kind;
use std::process::ExitCode;

const HELP: &str = "magintype - a typing test for the terminal

Usage:
  magintype [options]
  magintype download [language...]   fetch words and quotes for offline use
  magintype history                  personal bests and averages

Options:
  -o, --offline            never use the network
  -t, --time <seconds>     timed test (1-3600)
  -w, --words <count>      fixed number of words (1-1000)
  -q, --quote [length]     quote: all, short, medium, long, thicc
  -l, --language <name>    a Monkeytype language, e.g. english, english_1k, spanish
  -h, --help
  -V, --version

In the program: esc enters normal mode, then j/k mode, h/l length,
L language, i type, q quit. Tab starts a new test.";

fn number(value: Option<&String>, max: usize, flag: &str) -> Result<usize, String> {
    value
        .and_then(|v| v.parse().ok())
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| format!("{flag} needs a number from 1 to {max}"))
}

fn language(value: Option<&String>) -> Result<String, String> {
    value
        .filter(|v| data::valid_language(v))
        .cloned()
        .ok_or_else(|| "a language is a name like english or spanish".into())
}

fn download(languages: &[String]) -> Result<(), String> {
    let default = [Settings::load().language];
    let languages = if languages.is_empty() {
        &default[..]
    } else {
        languages
    };
    let mut failed = false;
    for name in languages {
        let name = language(Some(name))?;
        for (kind, what) in [(Kind::Words, "words"), (Kind::Quotes, "quotes")] {
            match data::fetch(kind, &name) {
                Ok(_) => println!("{name} {what}: downloaded"),
                Err(e) => {
                    failed = true;
                    eprintln!("{name} {what}: {e}");
                }
            }
        }
    }
    if failed {
        Err("some downloads failed".into())
    } else {
        Ok(())
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("download") => return download(&args[1..]),
        Some("history") => {
            println!("{}", history::summary(&history::read()));
            return Ok(());
        }
        _ => {}
    }
    let mut settings = Settings::load();
    let mut offline = false;
    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("magintype {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-o" | "--offline" => offline = true,
            "-t" | "--time" => {
                settings.time = number(args.next(), 3600, arg)?;
                settings.mode = Mode::Time;
            }
            "-w" | "--words" => {
                settings.words = number(args.next(), 1000, arg)?;
                settings.mode = Mode::Words;
            }
            "-q" | "--quote" => {
                settings.mode = Mode::Quote;
                if let Some(value) = args.peek().filter(|v| !v.starts_with('-')) {
                    settings.quote = LENGTHS
                        .iter()
                        .position(|l| l == value)
                        .ok_or_else(|| format!("unknown quote length '{value}'"))?;
                    args.next();
                }
            }
            "-l" | "--language" => settings.language = language(args.next())?,
            other => return Err(format!("unknown argument '{other}' (see --help)")),
        }
    }
    // init() also restores the terminal if the program panics.
    let mut terminal = ratatui::init();
    let result = App::new(settings, offline).run(&mut terminal);
    ratatui::restore();
    result.map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("magintype: {e}");
            ExitCode::FAILURE
        }
    }
}
