use std::env;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordPart {
    Literal(String),  // from '...', "..." or \x
    Unquoted(String), // eligible for *, ?, [...]
}

#[derive(Debug, PartialEq, Eq)]
pub enum Token {
    Word(Vec<WordPart>),
    Pipe,             // |
    RedirectIn,       // <
    RedirectOut,      // >
    RedirectApp,      // >>
    And,              // &&
    Or,               // ||
    Semi,             // ;
    RedirectErr,      // 2>
    RedirectErrApp,   // 2>>
    RedirectErrToOut, // 2>&1
}

fn push_char(current: &mut Vec<WordPart>, ch: char, literal: bool) {
    match (current.last_mut(), literal) {
        (Some(WordPart::Literal(s)), true) => s.push(ch),
        (Some(WordPart::Unquoted(s)), false) => s.push(ch),
        (_, true) => current.push(WordPart::Literal(ch.to_string())),
        (_, false) => current.push(WordPart::Unquoted(ch.to_string())),
    }
}

fn push_str(current: &mut Vec<WordPart>, text: &str, literal: bool) {
    for ch in text.chars() {
        push_char(current, ch, literal);
    }
}

fn push_current(current: &mut Vec<WordPart>, tokens: &mut Vec<Token>) {
    if !current.is_empty() {
        tokens.push(Token::Word(std::mem::take(current)));
    }
}

pub fn tokenize(input: &str, last_status: i32) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    let mut current: Vec<WordPart> = Vec::new();
    let mut in_single_quote = false;
    let mut in_double_quote = false;

    while let Some(ch) = chars.next() {
        if in_single_quote {
            if ch == '\'' {
                in_single_quote = false;
            } else {
                push_char(&mut current, ch, true);
            }
            continue;
        }

        if in_double_quote {
            match ch {
                '"' => in_double_quote = false,
                '$' => push_str(&mut current, &read_env_var(&mut chars, last_status), true),
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        match escaped {
                            '"' | '\\' | '$' | '`' => push_char(&mut current, escaped, true),
                            '\n' => {} // line continuation
                            _ => {
                                push_char(&mut current, '\\', true);
                                push_char(&mut current, escaped, true);
                            }
                        }
                    } else {
                        return Err("syntax error: trailing backslash".to_string());
                    }
                }
                _ => push_char(&mut current, ch, true),
            }
            continue;
        }

        match ch {
            '#' if current.is_empty() => {
                break;
            }
            '\'' => in_single_quote = true,
            '"' => in_double_quote = true,
            '$' => push_str(&mut current, &read_env_var(&mut chars, last_status), true),
            '~' if current.is_empty()
                && matches!(chars.peek(), None | Some('/') | Some(' ') | Some('\t')) =>
            {
                if let Ok(home) = env::var("HOME") {
                    push_str(&mut current, &home, true);
                } else {
                    push_char(&mut current, '~', true);
                }
            }
            '\\' => {
                if let Some(escaped) = chars.next() {
                    push_char(&mut current, escaped, true);
                } else {
                    return Err("syntax error: trailing backslash".to_string());
                }
            }
            ' ' | '\t' => {
                push_current(&mut current, &mut tokens);
            }

            ';' => {
                push_current(&mut current, &mut tokens);
                tokens.push(Token::Semi);
            }

            '&' => {
                push_current(&mut current, &mut tokens);
                if chars.peek() == Some(&'&') {
                    chars.next();
                    tokens.push(Token::And);
                } else {
                    return Err("syntax error: unexpected '&'".to_string());
                }
            }

            '|' => {
                push_current(&mut current, &mut tokens);
                if chars.peek() == Some(&'|') {
                    chars.next();
                    tokens.push(Token::Or);
                } else {
                    tokens.push(Token::Pipe);
                }
            }
            '<' => {
                push_current(&mut current, &mut tokens);
                tokens.push(Token::RedirectIn);
            }
            '>' => {
                if matches! (current.as_slice(), [WordPart::Unquoted(s)] if s == "2") {
                    current.clear();
                    if chars.peek() == Some(&'>') {
                        chars.next();
                        tokens.push(Token::RedirectErrApp);
                    } else if chars.peek() == Some(&'&') {
                        chars.next();
                        if chars.peek() == Some(&'1') {
                            chars.next();
                            tokens.push(Token::RedirectErrToOut);
                        } else {
                            return Err("syntax error: expected '1' after '2>&'".to_string());
                        }
                    } else {
                        tokens.push(Token::RedirectErr);
                    }
                } else {
                    push_current(&mut current, &mut tokens);
                    if chars.peek() == Some(&'>') {
                        chars.next();
                        tokens.push(Token::RedirectApp);
                    } else {
                        tokens.push(Token::RedirectOut);
                    }
                }
            }
            _ => push_char(&mut current, ch, false),
        }
    }
    push_current(&mut current, &mut tokens);

    if in_single_quote || in_double_quote {
        return Err("syntax error: unclosed quote".to_string());
    }

    Ok(tokens)
}

pub fn read_env_var(chars: &mut std::iter::Peekable<std::str::Chars>, last_status: i32) -> String {
    if chars.peek() == Some(&'?') {
        chars.next();
        return last_status.to_string();
    }

    let mut name = String::new();

    if chars.peek() == Some(&'{') {
        chars.next(); // consume '{'
        while let Some(&c) = chars.peek() {
            chars.next();
            if c == '}' {
                break;
            }
            name.push(c);
        }
    } else {
        while let Some(&c) = chars.peek() {
            if c.is_alphanumeric() || c == '_' {
                name.push(c);
                chars.next();
            } else {
                break;
            }
        }
    }

    if name.is_empty() {
        return "$".to_string(); // bare '$' stays literal
    }
    if name == "?" {
        return last_status.to_string();
    }

    env::var(&name).unwrap_or_default()
}
