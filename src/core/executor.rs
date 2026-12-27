use crate::core::parser::{ChainOp, ChainedPipeline, ParsedCommand};
use std::env;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};


pub enum ExecOutcome {
    Exit,
    Status(i32),
}

pub fn execute_command_list(chains: Vec<ChainedPipeline>) -> ExecOutcome {
    let mut last_status = 0;

    for entry in chains {
        let should_run = match entry.op {
            ChainOp::Always => true,
            ChainOp::And => last_status == 0,
            ChainOp::Or => last_status != 0,
        };

        if !should_run {
            continue;
        }

        match execute_pipeline(entry.pipeline) {
            ExecOutcome::Exit => return ExecOutcome::Exit,
            ExecOutcome::Status(code)=> last_status = code,
        }
    }

    ExecOutcome::Status(last_status)
}

pub fn execute_pipeline(pipeline: Vec<ParsedCommand>) -> ExecOutcome {
    let mut commands = pipeline.into_iter().peekable();
    let mut previous_command: Option<Child> = None;
    let mut exit_code: i32 = 0;

    while let Some(parsed) = commands.next() {
        match parsed.cmd.as_str() {
            "exit" => return ExecOutcome::Exit,
            "cd" => {
                let target = parsed
                    .args
                    .first()
                    .cloned()
                    .or_else(|| env::var("HOME").ok())
                    .unwrap_or_else(|| "/".to_string());
                if let Err(e) = env::set_current_dir(Path::new(&target)) {
                    eprintln!("cd: {e}");
                    exit_code = 1;
                } else {
                    exit_code = 0;
                }
                previous_command = None;
            }
            "export" => {
                exit_code = 0;
                for arg in &parsed.args {
                    if let Some((key, val)) = arg.split_once('=') {
                        // Safety: single-threaded shell loop
                        unsafe { env::set_var(key, val) };
                    } else {
                        eprintln!("export: expected KEY=VALUE");
                        exit_code = 1;
                    }
                }
                previous_command = None;
            }
            cmd => {
                let stdin_cfg = if let Some(path) = parsed.stdin_file {
                    match File::open(&path) {
                        Ok(file) => Stdio::from(file),
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            previous_command = None;
                            exit_code = 1;
                            break;
                        }
                    }
                } else {
                    previous_command
                        .take()
                        .and_then(|mut prev| prev.stdout.take())
                        .map(Stdio::from)
                        .unwrap_or_else(Stdio::inherit)
                };

                let stdout_cfg = if let Some((path, append)) = parsed.stdout_file {
                    let result = if append {
                        OpenOptions::new().create(true).append(true).open(&path)
                    } else {
                        OpenOptions::new()
                            .create(true)
                            .write(true)
                            .truncate(true)
                            .open(&path)
                    };

                    match result {
                        Ok(file) => Stdio::from(file),
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            previous_command = None;
                            exit_code = 1;
                            break;
                        }
                    }
                } else if commands.peek().is_some() {
                    Stdio::piped()
                } else {
                    Stdio::inherit()
                };

                let mut command = Command::new(cmd);
                command
                    .args(&parsed.args)
                    .stdin(stdin_cfg)
                    .stdout(stdout_cfg);

                unsafe {
                    command.pre_exec(|| {
                        libc::signal(libc::SIGINT, libc::SIG_DFL);
                        Ok(())
                    });
                }

                match command.spawn() {
                    Ok(child) => previous_command = Some(child),
                    Err(e) => {
                        previous_command = None;
                        eprintln!("{cmd}: {e}");
                        exit_code = match e.kind() {
                            ErrorKind::NotFound => 127,
                            ErrorKind::PermissionDenied => 126,
                            _ => 1,
                        };
                        break;
                    }
                }
            }
        }
    }

    if let Some(mut final_command) = previous_command {
        match final_command.wait() {
            Ok(status) => {
                exit_code = status
                    .code()
                    .or_else(|| status.signal().map(|sig| 128 + sig))
                    .unwrap_or(1);
            }
            Err(e) => {
                eprintln!("{e}");
                exit_code = 1;
            }
        }
    }

    ExecOutcome::Status(exit_code)
}