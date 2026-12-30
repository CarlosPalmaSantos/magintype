# magintype

A typing test for the terminal, inspired by [Monkeytype](https://github.com/monkeytypegame/monkeytype). Written in Rust.

## Install

With the [magin repository](https://github.com/CarlosPalmaSantos/magin-repos) added:

    sudo pacman -S magintype

From source:

    cargo install --path .

## Use

    magintype                      # settings last picked in the program (first: time 30, english)
    magintype -t 60                # 60 seconds
    magintype -w 25 -l spanish     # 25 Spanish words
    magintype -q short             # a short quote
    magintype --offline            # no network at all
    magintype download english spanish
    magintype history              # personal bests

Vim style. You start ready to type; `Esc` enters normal mode.

| Key | Action |
| --- | --- |
| Esc | normal mode (also stops the running test) |
| i, a, Enter | back to typing |
| j / k | change mode |
| h / l | change length |
| L | choose language |
| n | new text |
| r | repeat the same text (result screen) |
| q, :q | quit |
| Tab | new test |
| Ctrl+W, Ctrl+U | delete word |

In the language list: `j`/`k`, `gg`/`G`, `Ctrl+D`/`Ctrl+U`, `/` to search, `Enter` to pick,
`q` to go back. The result screen takes the normal mode keys directly. Arrows work too.

Colours are your terminal's own.

## Online and offline

Words and quotes are downloaded from Monkeytype's repository on first use, cached in
`~/.cache/magintype` and refreshed after a week. Without a network, or with `--offline`,
the cache is used. With no cache there is a small built-in English and Spanish word list
and a few English sentences.

Results go to `~/.local/share/magintype/history.jsonl`.

The downloaded words and quotes belong to the Monkeytype project (GPL-3.0) and the quoted
authors; this repository does not include them. The code here is MIT.
