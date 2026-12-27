use crate::core::lexer::{tokenize, Token};
use crate::core::parser::{parse_command_list, parse_pipeline, ChainOp};

// --- Lexer tests ---

#[test]
fn lex_basic_words_and_whitespace() {
    let tokens = tokenize("   echo   hello\tworld   ", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::Word("echo".into()),
            Token::Word("hello".into()),
            Token::Word("world".into()),
        ]
    );
}

#[test]
fn lex_pipes_and_redirections() {
    let tokens = tokenize("cat < in.txt | grep foo > out.txt >> log.txt", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::Word("cat".into()),
            Token::RedirectIn,
            Token::Word("in.txt".into()),
            Token::Pipe,
            Token::Word("grep".into()),
            Token::Word("foo".into()),
            Token::RedirectOut,
            Token::Word("out.txt".into()),
            Token::RedirectApp,
            Token::Word("log.txt".into()),
        ]
    );
}

#[test]
fn lex_chain_operators() {
    let tokens = tokenize("a && b || c; d", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::Word("a".into()),
            Token::And,
            Token::Word("b".into()),
            Token::Or,
            Token::Word("c".into()),
            Token::Semi,
            Token::Word("d".into()),
        ]
    );
}

#[test]
fn lex_operators_without_spaces() {
    let tokens = tokenize("a&&b||c;d|e>f>>g<h", 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::Word("a".into()),
            Token::And,
            Token::Word("b".into()),
            Token::Or,
            Token::Word("c".into()),
            Token::Semi,
            Token::Word("d".into()),
            Token::Pipe,
            Token::Word("e".into()),
            Token::RedirectOut,
            Token::Word("f".into()),
            Token::RedirectApp,
            Token::Word("g".into()),
            Token::RedirectIn,
            Token::Word("h".into()),
        ]
    );
}

#[test]
fn lex_quotes_preserve_operators_as_literals() {
    let tokens = tokenize(r#"echo 'a && b | c; d' "x || y""#, 0).unwrap();
    assert_eq!(
        tokens,
        vec![
            Token::Word("echo".into()),
            Token::Word("a && b | c; d".into()),
            Token::Word("x || y".into()),
        ]
    );
}

#[test]
fn lex_env_var_and_tilde_expansion() {
    let home = std::env::var("HOME").expect("HOME should be set");
    let tokens = tokenize("echo $HOME '$HOME' ~", 0).unwrap();

    assert_eq!(tokens[0], Token::Word("echo".into()));
    assert_eq!(tokens[1], Token::Word(home.clone()));
    assert_eq!(tokens[2], Token::Word("$HOME".into()));

    if let Ok(home) = std::env::var("HOME") {
        assert_eq!(tokens[3], Token::Word(home));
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
    for bad in ["&& echo hi", "|| echo hi", "; echo hi", "echo hi &&", "echo hi ||", "echo a && && echo b"] {
        let tokens = tokenize(bad, 0).unwrap();
        assert!(parse_command_list(tokens).is_err(), "expected error for: {bad}");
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
        vec![
            Token::Word("echo".into()),
            Token::Word("127".into()),
            Token::Word("127".into()),
            Token::Word("$?".into()),
            Token::Word("127".into()),
        ]
    );
}