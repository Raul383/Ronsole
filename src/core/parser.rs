use crate::core::lexer::Token;


#[derive(Debug)]
pub struct ParsedCommand {
    pub cmd: String,
    pub args: Vec<String>,
    pub stdin_file: Option<String>,
    pub stdout_file: Option<(String, bool)>, // (filename, append)
}

pub fn parse_pipeline(tokens: Vec<Token>) -> Result<Vec<ParsedCommand>, String> {
    let mut commands = Vec::new();
    let mut iter = tokens.into_iter();

    let mut current_args: Vec<String> = Vec::new();
    let mut stdin_file: Option<String> = None;
    let mut stdout_file: Option<(String, bool)> = None;

    let flush_command = |commands: &mut Vec<ParsedCommand>,
                         args: &mut Vec<String>,
                         stdin_f: &mut Option<String>,
                         stdout_f: &mut Option<(String, bool)>| {
        if !args.is_empty() {
            let cmd = args.remove(0);
            commands.push(ParsedCommand {
                cmd,
                args: std::mem::take(args),
                stdin_file: stdin_f.take(),
                stdout_file: stdout_f.take(),
            });
        }
    };

    while let Some(token) = iter.next() {
        match token {
            Token::Word(w) => current_args.push(w),
            Token::Pipe => {
                if current_args.is_empty() {
                    return Err("syntax error: unexpected '|'".to_string());
                }
                flush_command(
                    &mut commands,
                    &mut current_args,
                    &mut stdin_file,
                    &mut stdout_file,
                );
            }
            Token::RedirectIn => match iter.next() {
                Some(Token::Word(file)) => stdin_file = Some(file),
                _ => return Err("syntax error: expected file after '<'".to_string()),
            },
            Token::RedirectOut => match iter.next() {
                Some(Token::Word(file)) => stdout_file = Some((file, false)),
                _ => return Err("syntax error: expected file after '>'".to_string()),
            },
            Token::RedirectApp => match iter.next() {
                Some(Token::Word(file)) => stdout_file = Some((file, true)),
                _ => return Err("syntax error: expected file after '>>'".to_string()),
            },
        }
    }

    flush_command(
        &mut commands,
        &mut current_args,
        &mut stdin_file,
        &mut stdout_file,
    );

    Ok(commands)
}