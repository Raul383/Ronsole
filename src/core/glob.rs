use std::fs;
use std::path::{Path, PathBuf};

use crate::core::lexer::WordPart;

#[derive(Debug, Clone)]
enum CharItem {
    Single(char),
    Range(char, char),
}

#[derive(Debug, Clone)]
enum Atom {
    Literal(char),
    AnyChar,                                           // unquoted '?'
    AnySeq,                                            // unquoted '*'
    CharClass { negated: bool, items: Vec<CharItem> }, //unquoted '[...]'
}

#[derive(Debug)]
struct Segment {
    atoms: Vec<Atom>,
    raw: String,
    has_glob: bool,
}
/// Flattens a tokenized word into a plain String (used for command names,
/// redirection targets, and the no-match fallback).
pub fn join_word(parts: &[WordPart]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            WordPart::Literal(s) | WordPart::Unquoted(s) => out.push_str(s),
        }
    }
    out
}

pub fn expand_word(parts: &[WordPart]) -> Vec<String> {
    let (is_abs, has_trailing_slash, segments) = split_segments(parts);

    if !segments.iter().any(|s| s.has_glob) {
        return vec![join_word(parts)];
    }

    let start_dir = if is_abs {
        PathBuf::from("/")
    } else {
        PathBuf::new()
    };

    let mut matches = Vec::new();
    walk_segments(
        &start_dir,
        &segments,
        0,
        is_abs,
        has_trailing_slash,
        &mut matches,
    );

    if matches.is_empty() {
        vec![join_word(parts)]
    } else {
        matches.sort();
        matches
    }
}

fn split_segments(parts: &[WordPart]) -> (bool, bool, Vec<Segment>) {
    // Flatten into (char, is_unquoted) pairs so CharClass parsing works cleanly
    // even across adjacent WordParts like [a"-"z].
    let mut chars: Vec<(char, bool)> = Vec::new();
    for part in parts {
        match part {
            WordPart::Literal(s) => chars.extend(s.chars().map(|c| (c, false))),
            WordPart::Unquoted(s) => chars.extend(s.chars().map(|c| (c, true))),
        }
    }

    let is_abs = matches!(chars.first(), Some(&('/', true)));
    let has_trailing_slash = matches!(chars.last(), Some(&('/', true)));

    let mut segments = Vec::new();
    let mut start = 0;

    for i in 0..=chars.len() {
        let at_sep = i < chars.len() && chars[i] == ('/', true);
        if at_sep || i == chars.len() {
            if i > start {
                segments.push(compile_segment(&chars[start..i]));
            }
            start = i + 1;
        }
    }

    (is_abs, has_trailing_slash, segments)
}

fn compile_segment(slice: &[(char, bool)]) -> Segment {
    let mut atoms = Vec::new();
    let mut raw = String::with_capacity(slice.len());
    let mut has_glob = false;
    let mut i = 0;

    while i < slice.len() {
        let (ch, unquoted) = slice[i];
        raw.push(ch);

        if !unquoted {
            atoms.push(Atom::Literal(ch));
            i += 1;
            continue;
        }

        match ch {
            '*' => {
                has_glob = true;
                // Collapse consecutive '*' into a single AnySeq
                if !matches!(atoms.last(), Some(Atom::AnySeq)) {
                    atoms.push(Atom::AnySeq);
                }
                i += 1;
            }
            '?' => {
                has_glob = true;
                atoms.push(Atom::AnyChar);
                i += 1;
            }
            '[' => {
                if let Some((atom, next_i)) = parse_char_class(slice, i) {
                    has_glob = true;
                    for &(c, _) in &slice[i + 1..next_i] {
                        raw.push(c);
                    }
                    atoms.push(atom);
                    i = next_i;
                } else {
                    // Unclosed '[' is treated as a literal '['
                    atoms.push(Atom::Literal('['));
                    i += 1;
                }
            }
            _ => {
                atoms.push(Atom::Literal(ch));
                i += 1;
            }
        }
    }

    Segment {
        atoms,
        raw,
        has_glob,
    }
}

fn parse_char_class(slice: &[(char, bool)], start: usize) -> Option<(Atom, usize)> {
    let mut i = start + 1;
    if i >= slice.len() {
        return None;
    }

    let negated = if matches!(slice[i], ('!', true) | ('^', true)) {
        i += 1;
        true
    } else {
        false
    };

    let mut items = Vec::new();
    let first_item_idx = i;

    while i < slice.len() {
        let (ch, unquoted) = slice[i];
        if ch == ']' && unquoted && i > first_item_idx {
            return Some((Atom::CharClass { negated, items }, i + 1));
        }

        if i + 2 < slice.len()
            && slice[i + 1] == ('-', true)
            && !(slice[i + 2].0 == ']' && slice[i + 2].1)
        {
            items.push(CharItem::Range(ch, slice[i + 2].0));
            i += 3;
        } else {
            items.push(CharItem::Single(ch));
            i += 1;
        }
    }

    None // no closing ']' found
}

fn walk_segments(
    current_dir: &Path,
    segments: &[Segment],
    idx: usize,
    is_abs: bool,
    has_trailing_slash: bool,
    out: &mut Vec<String>,
) {
    if idx == segments.len() {
        if has_trailing_slash && !current_dir.is_dir() {
            return;
        }
        let mut s = current_dir.to_string_lossy().into_owned();
        if has_trailing_slash && !s.ends_with('/') {
            s.push('/')
        }
        out.push(s);
        return;
    }

    let seg = &segments[idx];
    let is_last = idx + 1 == segments.len();

    if !seg.has_glob {
        let next_path = if current_dir.as_os_str().is_empty() {
            PathBuf::from(&seg.raw)
        } else {
            current_dir.join(&seg.raw)
        };
        if next_path.exists() && (is_last || next_path.is_dir()) {
            walk_segments(
                &next_path,
                segments,
                idx + 1,
                is_abs,
                has_trailing_slash,
                out,
            );
        }
        return;
    }

    let read_target = if current_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        current_dir
    };

    let Ok(entries) = fs::read_dir(read_target) else {
        return;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };

        if !matches_atoms(&seg.atoms, name_str) {
            continue;
        }

        let next_path = if current_dir.as_os_str().is_empty() {
            PathBuf::from(name_str)
        } else {
            current_dir.join(name_str)
        };

        if is_last || next_path.is_dir() {
            walk_segments(
                &next_path,
                segments,
                idx + 1,
                is_abs,
                has_trailing_slash,
                out,
            );
        }
    }
}

fn matches_atoms(atoms: &[Atom], name: &str) -> bool {
    // Dotfile rule: leading '.' only matches if the pattern starts with a literal '.'
    if name.starts_with('.') && !matches!(atoms.first(), Some(Atom::Literal('.'))) {
        return false;
    }

    let chars: Vec<char> = name.chars().collect();
    let (mut ai, mut ci) = (0, 0);
    let mut star_idx: Option<usize> = None;
    let mut match_ci = 0;

    while ci < chars.len() {
        if ai < atoms.len() && atom_matches(&atoms[ai], chars[ci]) {
            ai += 1;
            ci += 1;
        } else if ai < atoms.len() && matches!(atoms[ai], Atom::AnySeq) {
            star_idx = Some(ai);
            match_ci = ci;
            ai += 1;
        } else if let Some(si) = star_idx {
            ai = si + 1;
            match_ci += 1;
            ci = match_ci;
        } else {
            return false;
        }
    }

    while ai < atoms.len() && matches!(atoms[ai], Atom::AnySeq) {
        ai += 1;
    }

    ai == atoms.len()
}

fn atom_matches(atom: &Atom, ch: char) -> bool {
    match atom {
        Atom::Literal(expected) => ch == *expected,
        Atom::AnyChar => true,
        Atom::AnySeq => false, // handled directly in matches_atoms
        Atom::CharClass { negated, items } => {
            let hit = items.iter().any(|item| match item {
                CharItem::Single(c) => ch == *c,
                CharItem::Range(start, end) => ch >= *start && ch <= *end,
            });
            if *negated { !hit } else { hit }
        }
    }
}
