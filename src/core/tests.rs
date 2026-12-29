use crate::core::glob::expand_word;
use crate::core::history::{HistoryScope, HistoryStore};
use crate::core::lexer::{Token, WordPart, tokenize};
use crate::core::parser::{ChainOp, parse_command_list, parse_pipeline};

fn unq(s: &str) -> Token {
    Token::Word(vec![WordPart::Unquoted(s.into())])
}

fn lit(s: &str) -> Token {
    Token::Word(vec![WordPart::Literal(s.into())])
}

// --- Lexer tests ---

#[test]
fn lex_basic_words_and_whitespace() {
    let tokens = tokenize("   echo   hello\tworld   ", 0).unwrap();
    assert_eq!(tokens, vec![unq("echo"), unq("hello"), unq("world"),]);
}

#[test]
fn lex_pipes_and_redirections() {
    let tokens = tokenize("cat < in.txt | grep foo > out.txt >> log.txt", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            unq("cat"),
            Token::RedirectIn,
            unq("in.txt"),
            Token::Pipe,
            unq("grep"),
            unq("foo"),
            Token::RedirectOut,
            unq("out.txt"),
            Token::RedirectApp,
            unq("log.txt"),
        ]
    );
}

#[test]
fn lex_chain_operators() {
    let tokens = tokenize("a && b || c; d", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            unq("a"),
            Token::And,
            unq("b"),
            Token::Or,
            unq("c"),
            Token::Semi,
            unq("d"),
        ]
    );
}

#[test]
fn lex_operators_without_spaces() {
    let tokens = tokenize("a&&b||c;d|e>f>>g<h", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            unq("a"),
            Token::And,
            unq("b"),
            Token::Or,
            unq("c"),
            Token::Semi,
            unq("d"),
            Token::Pipe,
            unq("e"),
            Token::RedirectOut,
            unq("f"),
            Token::RedirectApp,
            unq("g"),
            Token::RedirectIn,
            unq("h"),
        ]
    );
}

#[test]
fn lex_quotes_preserve_operators_as_literals() {
    let tokens = tokenize(r#"echo 'a && b | c; d' "x || y""#, 0).unwrap();
    assert_eq!(
        tokens,
        vec![unq("echo"), lit("a && b | c; d"), lit("x || y"),]
    );
}

#[test]
fn lex_env_var_and_tilde_expansion() {
    let home = std::env::var("HOME").expect("HOME should be set");
    let tokens = tokenize("echo $HOME '$HOME' ~", 0).unwrap();

    assert_eq!(tokens[0], unq("echo"));
    assert_eq!(tokens[1], lit(&home));
    assert_eq!(tokens[2], lit("$HOME"));

    if let Ok(home) = std::env::var("HOME") {
        assert_eq!(tokens[3], lit(&home));
    }
}

#[test]
fn lex_single_ampersand_is_error() {
    assert!(tokenize("echo hi &", 0).is_err());
    assert!(tokenize("echo hi & echo bye", 0).is_err());
}

// --- Parser tests ---

#[test]
fn parse_single_pipeline_lengths() {
    let tokens = tokenize("cmd1 | cmd2 && cmd3 || cmd4; cmd5", 0).unwrap();
    let chains = parse_command_list(tokens).unwrap();

    assert_eq!(chains.len(), 4);
    assert_eq!(chains[0].op, ChainOp::Always);
    assert_eq!(chains[0].pipeline.len(), 2);

    assert_eq!(chains[1].op, ChainOp::And);
    assert_eq!(chains[1].pipeline.len(), 1);

    assert_eq!(chains[2].op, ChainOp::Or);
    assert_eq!(chains[2].pipeline.len(), 1);

    assert_eq!(chains[3].op, ChainOp::Always);
    assert_eq!(chains[3].pipeline.len(), 1);
}

#[test]
fn parse_invalid_control_operators_error() {
    for bad in [
        "&& echo hi",
        "|| echo hi",
        "; echo hi",
        "echo hi &&",
        "echo hi ||",
        "echo a && && echo b",
    ] {
        let tokens = tokenize(bad, 0).unwrap();
        assert!(
            parse_command_list(tokens).is_err(),
            "expected error for: {bad}"
        );
    }
}

#[test]
fn parse_pipeline_rejects_control_operators() {
    let tokens = tokenize("echo a && echo b", 0).unwrap();
    assert!(parse_pipeline(tokens).is_err());
}

#[test]
fn lex_last_exit_status_expansion() {
    let tokens = tokenize("echo $? \"$?\" '$?' ${?}", 127).unwrap();
    assert_eq!(
        tokens,
        vec![unq("echo"), lit("127"), lit("127"), lit("$?"), lit("127"),]
    );
}

fn seed_history() -> HistoryStore {
    let store = HistoryStore::open(":memory:").unwrap();
    store
        .record("cargo build", "/home/raul/ronsole", Some("ronsole"), 0)
        .unwrap();
    store
        .record("cargo test", "/home/raul/ronsole", Some("ronsole"), 101)
        .unwrap();
    store
        .record("ls -la", "/home/raul/downloads", None, 0)
        .unwrap();
    store
        .record("git status", "/home/raul/other", Some("other"), 0)
        .unwrap();
    store
        .record("cargo run", "/home/raul/ronsole", Some("ronsole"), 0)
        .unwrap();
    store
}

#[test]
fn history_search_general_other_order_and_limit() {
    let store = seed_history();

    let entries = store.search(HistoryScope::General, None, None, 2).unwrap();

    assert_eq!(entries.len(), 2);
    // Newest first (id DESC tie-breaks same-second timestamp)
    assert_eq!(entries[0].command, "cargo run");
    assert_eq!(entries[1].command, "git status");
}

#[test]
fn history_search_by_workspace() {
    let store = seed_history();

    let entries = store
        .search(HistoryScope::Workspace("ronsole"), None, None, 10)
        .unwrap();

    let cmds: Vec<&str> = entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(cmds, vec!["cargo run", "cargo test", "cargo build"]);
}

#[test]
fn history_search_by_cwd() {
    let store = seed_history();

    let entries = store
        .search(
            HistoryScope::General,
            Some("/home/raul/downloads"),
            None,
            10,
        )
        .unwrap();

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].command, "ls -la");
}

#[test]
fn history_search_by_keyword() {
    let store = seed_history();

    let entries = store
        .search(HistoryScope::General, None, Some("cargo"), 10)
        .unwrap();

    let cmds: Vec<&str> = entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(cmds, vec!["cargo run", "cargo test", "cargo build"]);
}

#[test]
fn history_search_combined_filters() {
    let store = seed_history();

    let entries = store
        .search(
            HistoryScope::Workspace("ronsole"),
            Some("/home/raul/ronsole"),
            Some("test"),
            10,
        )
        .unwrap();

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].command, "cargo test");
    assert_eq!(entries[0].exit_code, 101);
}

#[test]
fn history_rename_workspace() {
    let store = seed_history();

    let updated = store.rename_workspace("ronsole", "shell").unwrap();
    assert_eq!(updated, 3);

    let old_entries = store
        .search(HistoryScope::Workspace("ronsole"), None, None, 10)
        .unwrap();
    let new_entries = store
        .search(HistoryScope::Workspace("shell"), None, None, 10)
        .unwrap();

    assert!(old_entries.is_empty());
    assert_eq!(new_entries.len(), 3);
}

// --- Glob tests ---

fn make_glob_temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ronsole_glob_{}_{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn word_parts(input: &str) -> Vec<WordPart> {
    match tokenize(input, 0).unwrap().into_iter().next().unwrap() {
        Token::Word(parts) => parts,
        other => panic!("expected Word token, got {other:?}"),
    }
}

#[test]
fn glob_star_question_and_sorting() {
    let dir = make_glob_temp_dir("basic");
    for f in ["b.rs", "a.rs", "c.txt", "f1.rs", "f12.rs", ".hidden.rs"] {
        std::fs::write(dir.join(f), "").unwrap();
    }

    let star_rs = expand_word(&word_parts(&format!("{}/*.rs", dir.display())));
    assert_eq!(
        star_rs,
        vec![
            format!("{}/a.rs", dir.display()),
            format!("{}/b.rs", dir.display()),
            format!("{}/f1.rs", dir.display()),
            format!("{}/f12.rs", dir.display()),
        ]
    );

    let q_rs = expand_word(&word_parts(&format!("{}/f?.rs", dir.display())));
    assert_eq!(q_rs, vec![format!("{}/f1.rs", dir.display())]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glob_dotfiles_require_leading_dot() {
    let dir = make_glob_temp_dir("dotfiles");
    std::fs::write(dir.join("visible.txt"), "").unwrap();
    std::fs::write(dir.join(".secret"), "").unwrap();

    let normal = expand_word(&word_parts(&format!("{}/*", dir.display())));
    assert_eq!(normal, vec![format!("{}/visible.txt", dir.display())]);

    let hidden = expand_word(&word_parts(&format!("{}/.*", dir.display())));
    assert_eq!(hidden, vec![format!("{}/.secret", dir.display())]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glob_mixed_quoting_and_escapes() {
    let dir = make_glob_temp_dir("quoting");
    std::fs::write(dir.join("*literal.rs"), "").unwrap();
    std::fs::write(dir.join("normal.rs"), "").unwrap();

    // Quoted '*' stays literal and does not match anything -> fallback
    let quoted = expand_word(&word_parts(&format!("{}/\"*.rs\"", dir.display())));
    assert_eq!(quoted, vec![format!("{}/*.rs", dir.display())]);

    // Escaped first '*', unquoted second '*' -> matches only '*literal.rs'
    let escaped = expand_word(&word_parts(&format!(r"{}/\**.rs", dir.display())));
    assert_eq!(escaped, vec![format!("{}/*literal.rs", dir.display())]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glob_char_classes_and_unclosed_bracket() {
    let dir = make_glob_temp_dir("classes");
    for f in ["a1.txt", "b2.txt", "c3.txt", "[raw.txt"] {
        std::fs::write(dir.join(f), "").unwrap();
    }

    let range = expand_word(&word_parts(&format!("{}/[a-b]?.txt", dir.display())));
    assert_eq!(
        range,
        vec![
            format!("{}/a1.txt", dir.display()),
            format!("{}/b2.txt", dir.display()),
        ]
    );

    let negated = expand_word(&word_parts(&format!("{}/[!a-b]?.txt", dir.display())));
    assert_eq!(negated, vec![format!("{}/c3.txt", dir.display())]);

    let unclosed = expand_word(&word_parts(&format!("{}/[raw.txt", dir.display())));
    assert_eq!(unclosed, vec![format!("{}/[raw.txt", dir.display())]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glob_multi_segment_and_no_match_fallback() {
    let dir = make_glob_temp_dir("nested");
    std::fs::create_dir_all(dir.join("sub1")).unwrap();
    std::fs::create_dir_all(dir.join("sub2")).unwrap();
    std::fs::write(dir.join("sub1/one.rs"), "").unwrap();
    std::fs::write(dir.join("sub2/two.rs"), "").unwrap();

    let nested = expand_word(&word_parts(&format!("{}/*/*.rs", dir.display())));
    assert_eq!(
        nested,
        vec![
            format!("{}/sub1/one.rs", dir.display()),
            format!("{}/sub2/two.rs", dir.display()),
        ]
    );

    let missing = expand_word(&word_parts(&format!("{}/*.doesnotexist", dir.display())));
    assert_eq!(missing, vec![format!("{}/*.doesnotexist", dir.display())]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glob_env_var_stays_literal() {
    // Safety rule: unquoted $VAR is WordPart::Literal and never globs
    let dir = make_glob_temp_dir("envvar");
    std::fs::write(dir.join("a.rs"), "").unwrap();

    let pat = format!("{}/*.rs", dir.display());
    let parts = vec![WordPart::Literal(pat.clone())];
    assert_eq!(expand_word(&parts), vec![pat]);

    let _ = std::fs::remove_dir_all(&dir);
}
