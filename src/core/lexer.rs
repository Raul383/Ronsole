use std::env;


#[derive(Debug)]
pub enum Token {
    Word(String),
    Pipe,        // |
    RedirectIn,  // <
    RedirectOut, // >
    RedirectApp, // >>
}

pub fn tokenize(input: &str) -> Result<Vec<Token>, String> {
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
                '$' => current.push_str(&read_env_var(&mut chars)),
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        current.push(escaped);
                    } else {
                        return Err("syntax error: trailing backslash".to_string());
                    }
                }
                _ => current.push(ch),
            }
            continue;
        }

        match ch {
            '\'' => in_single_quote = true,
            '"' => in_double_quote = true,
            '$' => current.push_str(&read_env_var(&mut chars)),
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
                if !current.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut current)));
                }
            }
            '|' => {
                if !current.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut current)));
                }
                tokens.push(Token::Pipe);
            }
            '<' => {
                if !current.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut current)));
                }
                tokens.push(Token::RedirectIn);
            }
            '>' => {
                if !current.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut current)));
                }
                if chars.peek() == Some(&'>') {
                    chars.next();
                    tokens.push(Token::RedirectApp);
                } else {
                    tokens.push(Token::RedirectOut);
                }
            }
            _ => current.push(ch),
        }
    }

    if in_single_quote || in_double_quote {
        return Err("syntax error: unclosed quote".to_string());
    }

    if !current.is_empty() {
        tokens.push(Token::Word(current));
    }

    Ok(tokens)
}

pub fn read_env_var(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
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

    env::var(&name).unwrap_or_default()
}