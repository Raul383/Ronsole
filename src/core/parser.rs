use crate::core::glob::join_word;
use crate::core::lexer::{Token, WordPart};

#[derive(Debug)]
pub struct ParsedCommand {
    pub cmd: String,
    pub args: Vec<Vec<WordPart>>,
    pub stdin_file: Option<String>,
    pub stdout_file: Option<(String, bool)>, // (filename, append)
    pub stderr_file: Option<(String, bool)>, // (filename, append)
    pub stderr_to_stdout: bool,              // 2>&1
}

pub fn parse_pipeline(tokens: Vec<Token>) -> Result<Vec<ParsedCommand>, String> {
    let mut commands = Vec::new();
    let mut iter = tokens.into_iter();

    let mut current_args: Vec<Vec<WordPart>> = Vec::new();
    let mut stdin_file: Option<String> = None;
    let mut stdout_file: Option<(String, bool)> = None;
    let mut stderr_file: Option<(String, bool)> = None;
    let mut stderr_to_stdout = false;

    let flush_command = |commands: &mut Vec<ParsedCommand>,
                         args: &mut Vec<Vec<WordPart>>,
                         stdin_f: &mut Option<String>,
                         stdout_f: &mut Option<(String, bool)>,
                         stderr_f: &mut Option<(String, bool)>,
                         stderr_to_stdout: &mut bool| {
        if !args.is_empty() {
            let cmd = join_word(&args.remove(0));
            commands.push(ParsedCommand {
                cmd,
                args: std::mem::take(args),
                stdin_file: stdin_f.take(),
                stdout_file: stdout_f.take(),
                stderr_file: stderr_f.take(),
                stderr_to_stdout: std::mem::replace(stderr_to_stdout, false),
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
                    &mut stderr_file,
                    &mut stderr_to_stdout,
                );
            }
            Token::RedirectIn => match iter.next() {
                Some(Token::Word(file)) => stdin_file = Some(join_word(&file)),
                _ => return Err("syntax error: expected file after '<'".to_string()),
            },
            Token::RedirectOut => match iter.next() {
                Some(Token::Word(file)) => stdout_file = Some((join_word(&file), false)),
                _ => return Err("syntax error: expected file after '>'".to_string()),
            },
            Token::RedirectApp => match iter.next() {
                Some(Token::Word(file)) => stdout_file = Some((join_word(&file), true)),
                _ => return Err("syntax error: expected file after '>>'".to_string()),
            },
            Token::And | Token::Or | Token::Semi => {
                return Err("syntax error: unexpected control operator".to_string());
            }
            Token::RedirectErr => match iter.next() {
                Some(Token::Word(file)) => {
                    stderr_file = Some((join_word(&file), false));
                    stderr_to_stdout = false;
                }
                _ => return Err("syntax error: expected file after '2>'".to_string()),
            },
            Token::RedirectErrApp => match iter.next() {
                Some(Token::Word(file)) => {
                    stderr_file = Some((join_word(&file), true));
                    stderr_to_stdout = false;
                }
                _ => return Err("syntax error: expected file after '2>>'".to_string()),
            },
            Token::RedirectErrToOut => {
                stderr_to_stdout = true;
                stderr_file = None;
            }
        }
    }

    flush_command(
        &mut commands,
        &mut current_args,
        &mut stdin_file,
        &mut stdout_file,
        &mut stderr_file,
        &mut stderr_to_stdout,
    );

    Ok(commands)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainOp {
    Always, // first command, or after ';'
    And,    // after '&&'
    Or,     // after '||'
}

#[derive(Debug)]
pub struct ChainedPipeline {
    pub op: ChainOp,
    pub pipeline: Vec<ParsedCommand>,
}

pub fn parse_command_list(tokens: Vec<Token>) -> Result<Vec<ChainedPipeline>, String> {
    let mut chains = Vec::new();
    let mut current_op = ChainOp::Always;
    let mut current_tokens = Vec::new();

    for token in tokens {
        match token {
            Token::Semi | Token::And | Token::Or => {
                if current_tokens.is_empty() {
                    return Err("syntax error: unexpected control operator".to_string());
                }
                let pipeline = parse_pipeline(std::mem::take(&mut current_tokens))?;
                chains.push(ChainedPipeline {
                    op: current_op,
                    pipeline,
                });
                current_op = match token {
                    Token::Semi => ChainOp::Always,
                    Token::And => ChainOp::And,
                    Token::Or => ChainOp::Or,
                    _ => unreachable!(),
                };
            }
            other => current_tokens.push(other),
        }
    }

    if !current_tokens.is_empty() {
        let pipeline = parse_pipeline(current_tokens)?;
        chains.push(ChainedPipeline {
            op: current_op,
            pipeline,
        });
    } else if current_op != ChainOp::Always {
        return Err("syntax error: expected command after operator".to_string());
    }

    Ok(chains)
}
