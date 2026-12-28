use std::env;


#[derive(Debug, PartialEq, Eq)]
pub enum Token {
    Word(String),
    Pipe,               // |
    RedirectIn,         // <
    RedirectOut,        // >
    RedirectApp,        // >>
    And,                // &&
    Or,                 // ||
    Semi,               // ;
    RedirectErr,        // 2>
    RedirectErrApp,     // 2>>
    RedirectErrToOut,   // 2>&1
}

fn push_current(current: &mut String, tokens: &mut Vec<Token>) {
    if !current.is_empty() {
        tokens.push(Token::Word(std::mem::take(current)));
    }
}

pub fn tokenize(input: &str, last_status: i32) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    let mut current = String::new();
    let mut in_single_quote = false;
    let mut in_double_quote = false;

    while let Some(ch) = chars.next() {
        if in_single_quote {
            if ch == '\'' {
                in_single_quote = false;
            } else {
                current.push(ch);
            }
            continue;
        }

        if in_double_quote {
            match ch {
                '"' => in_double_quote = false,
                '$' => current.push_str(&read_env_var(&mut chars, last_status)),
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        match escaped {
                            '"' | '\\' | '$' | '`' => current.push(escaped),
                            '\n' => {} // line continuation
                            _ => {
                                current.push('\\');
                                current.push(escaped);
                            }
                        }
                    } else {
                        return Err("syntax error: trailing backslash".to_string());
                    }
                }
                _ => current.push(ch),
            }
            continue;
        }

        match ch {
            '#' if current.is_empty() => {
                break;
            }
            '\'' => in_single_quote = true,
            '"' => in_double_quote = true,
            '$' => current.push_str(&read_env_var(&mut chars, last_status)),
            '~' if current.is_empty()
                && matches!(chars.peek(), None | Some('/') | Some(' ') | Some('\t')) =>
            {
                if let Ok(home) = env::var("HOME") {
                    current.push_str(&home);
                } else {
                    current.push('~');
                }
            }
            '\\' => {
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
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
                if current == "2" {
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
            _ => current.push(ch),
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