use crate::core::glob::expand_word;
use crate::core::parser::{ChainOp, ChainedPipeline, ParsedCommand};
use std::env;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::io::FromRawFd;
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
            ExecOutcome::Status(code) => last_status = code,
        }
    }

    ExecOutcome::Status(last_status)
}

fn open_stdout_file(path: &str, append: bool) -> Result<File, String> {
    let result = if append {
        OpenOptions::new().create(true).append(true).open(path)
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
    };
    result.map_err(|e| format!("{path}: {e}"))
}

/// Sends a built-in's output to a file (`>`/`>>`), a pipe (`|`), or stdout.
/// Returns `Ok(Some(read_end))` if piped, `Ok(None)` otherwise.
fn emit_builtin_output(
    output: String,
    stdout_file: Option<(String, bool)>,
    has_next: bool,
) -> Result<Option<Stdio>, String> {
    if let Some((path, append)) = stdout_file {
        let mut file = open_stdout_file(&path, append)?;
        file.write_all(output.as_bytes())
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(None)
    } else if has_next {
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err("pipe failed".to_string());
        }
        let reader = unsafe { Stdio::from_raw_fd(fds[0]) };
        let mut writer = unsafe { File::from_raw_fd(fds[1]) };
        // Write on a separate thread so large outputs (e.g `env`) can't fill
        // the 64KB pipe buffer and deadlock before the next command reads it.
        std::thread::spawn(move || {
            let _ = writer.write_all(output.as_bytes());
        });
        Ok(Some(reader))
    } else {
        print!("{output}");
        let _ = std::io::stdout().flush();
        Ok(None)
    }
}

fn emit_builtin_io(
    mut stdout: String,
    stderr: String,
    parsed: &ParsedCommand,
    has_next: bool,
) -> Result<Option<Stdio>, String> {
    if !stderr.is_empty() {
        if let Some((path, append)) = &parsed.stderr_file {
            let mut file = open_stdout_file(path, *append)?;
            file.write_all(stderr.as_bytes())
                .map_err(|e| format!("{path}: {e}"))?;
        } else if parsed.stderr_to_stdout {
            stdout.push_str(&stderr);
        } else {
            eprint!("{stderr}");
            let _ = std::io::stderr().flush();
        }
    } else if let Some((path, append)) = &parsed.stderr_file {
        // Still create/truncate the error file even when there's no error
        let _ = open_stdout_file(path, *append)?;
    }

    emit_builtin_output(stdout, parsed.stdout_file.clone(), has_next)
}

pub fn execute_pipeline(pipeline: Vec<ParsedCommand>) -> ExecOutcome {
    let mut children: Vec<Child> = Vec::new();
    let mut previous_command: Option<Child> = None;
    let mut previous_pipe: Option<Stdio> = None;
    let mut commands = pipeline.into_iter().peekable();
    let mut exit_code: i32 = 0;

    while let Some(parsed) = commands.next() {
        let expanded_args: Vec<String> = parsed.args.iter().flat_map(|w| expand_word(w)).collect();
        match parsed.cmd.as_str() {
            "exit" => return ExecOutcome::Exit,
            "cd" => {
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                let old_pwd = env::current_dir()
                    .ok()
                    .map(|p| p.to_string_lossy().to_string());
                let mut err = String::new();

                let target = match expanded_args.first().map(String::as_str) {
                    Some("-") => match env::var("OLDPWD") {
                        Ok(prev) => Some((prev.clone(), format!("{prev}\n"))),
                        Err(_) => {
                            err.push_str("cd: OLDPWD not set\n");
                            exit_code = 1;
                            None
                        }
                    },
                    Some(dir) => Some((dir.to_string(), String::new())),
                    None => Some((
                        env::var("HOME").unwrap_or_else(|_| "/".to_string()),
                        String::new(),
                    )),
                };

                let mut out = String::new();
                if let Some((dir, msg)) = target {
                    if let Err(e) = env::set_current_dir(Path::new(&dir)) {
                        err.push_str(&format!("cd: {e}\n"));
                        exit_code = 1;
                    } else {
                        out = msg;
                        if let Some(old) = old_pwd {
                            // Safety: single-threaded shell loop
                            unsafe { env::set_var("OLDPWD", old) };
                        }
                        if let Ok(new_pwd) = env::current_dir() {
                            unsafe { env::set_var("PWD", new_pwd.to_string_lossy().as_ref()) };
                        }
                        exit_code = 0;
                    }
                }

                match emit_builtin_io(out, err, &parsed, commands.peek().is_some()) {
                    Ok(pipe) => previous_pipe = pipe,
                    Err(e) => {
                        eprintln!("cd: {e}");
                        exit_code = 1;
                        break;
                    }
                }
            }
            "export" => {
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                exit_code = 0;
                let mut err = String::new();
                for arg in &expanded_args {
                    if let Some((key, val)) = arg.split_once('=') {
                        // Safety: single-threaded shell loop
                        unsafe { env::set_var(key, val) };
                    } else {
                        err.push_str("export: expected KEY=VALUE\n");
                        exit_code = 1;
                    }
                }
                match emit_builtin_io(String::new(), err, &parsed, commands.peek().is_some()) {
                    Ok(pipe) => previous_pipe = pipe,
                    Err(e) => {
                        eprintln!("export: {e}");
                        exit_code = 1;
                        break;
                    }
                }
            }
            "pwd" => {
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                let (out, err) = match env::current_dir() {
                    Ok(dir) => {
                        exit_code = 0;
                        (format!("{}\n", dir.display()), String::new())
                    }
                    Err(e) => {
                        exit_code = 1;
                        (String::new(), format!("pwd: {e}\n"))
                    }
                };
                match emit_builtin_io(out, err, &parsed, commands.peek().is_some()) {
                    Ok(pipe) => previous_pipe = pipe,
                    Err(e) => {
                        eprintln!("pwd: {e}");
                        exit_code = 1;
                        break;
                    }
                }
            }
            "echo" => {
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                let (skip_newline, rest) =
                    if expanded_args.first().map(String::as_str) == Some("-n") {
                        (true, &expanded_args[1..])
                    } else {
                        (false, expanded_args.as_slice())
                    };
                let mut out = rest.join(" ");
                if !skip_newline {
                    out.push('\n');
                }
                match emit_builtin_io(out, String::new(), &parsed, commands.peek().is_some()) {
                    Ok(pipe) => {
                        previous_pipe = pipe;
                        exit_code = 0;
                    }
                    Err(e) => {
                        eprintln!("echo: {e}");
                        exit_code = 1;
                        break;
                    }
                }
            }
            "unset" => {
                for key in &expanded_args {
                    //Safety: single-threaded shell loop
                    unsafe { env::remove_var(key) };
                }
                exit_code = 0;
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                previous_pipe = None;
            }
            "env" => {
                if let Some(prev) = previous_command.take() {
                    children.push(prev);
                }
                let mut out = String::new();
                for (key, val) in env::vars() {
                    out.push_str(&format!("{key}={val}\n"));
                }
                match emit_builtin_io(out, String::new(), &parsed, commands.peek().is_some()) {
                    Ok(pipe) => {
                        previous_pipe = pipe;
                        exit_code = 0;
                    }
                    Err(e) => {
                        eprintln!("env: {e}");
                        exit_code = 1;
                        break;
                    }
                }
            }
            cmd => {
                let stdin_cfg = if let Some(path) = parsed.stdin_file {
                    if let Some(prev) = previous_command.take() {
                        children.push(prev);
                    }
                    match File::open(&path) {
                        Ok(file) => Stdio::from(file),
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            exit_code = 1;
                            break;
                        }
                    }
                } else if let Some(pipe) = previous_pipe.take() {
                    pipe
                } else if let Some(mut prev) = previous_command.take() {
                    let stdio = prev
                        .stdout
                        .take()
                        .map(Stdio::from)
                        .unwrap_or_else(Stdio::inherit);
                    children.push(prev);
                    stdio
                } else {
                    Stdio::inherit()
                };

                let mut stdout_clone_for_err: Option<Stdio> = None;

                let stdout_cfg = if let Some((path, append)) = parsed.stdout_file {
                    match open_stdout_file(&path, append) {
                        Ok(file) => {
                            if parsed.stderr_to_stdout {
                                stdout_clone_for_err = file.try_clone().ok().map(Stdio::from);
                            }
                            Stdio::from(file)
                        }
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            exit_code = 1;
                            break;
                        }
                    }
                } else if commands.peek().is_some() {
                    Stdio::piped()
                } else {
                    Stdio::inherit()
                };

                let stderr_cfg = if let Some((path, append)) = parsed.stderr_file {
                    match open_stdout_file(&path, append) {
                        Ok(file) => Stdio::from(file),
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            exit_code = 1;
                            break;
                        }
                    }
                } else if parsed.stderr_to_stdout {
                    if let Some(cloned) = stdout_clone_for_err {
                        cloned
                    } else {
                        // Piping `cmd 2>&1 | next`: handled via pre_exec dup2(1, 2)
                        Stdio::inherit()
                    }
                } else {
                    Stdio::inherit()
                };

                let mut command = Command::new(cmd);
                command
                    .args(&expanded_args)
                    .stdin(stdin_cfg)
                    .stdout(stdout_cfg)
                    .stderr(stderr_cfg);

                let dup_stderr_to_stdout = parsed.stderr_to_stdout && commands.peek().is_some();
                unsafe {
                    command.pre_exec(move || {
                        libc::signal(libc::SIGINT, libc::SIG_DFL);
                        if dup_stderr_to_stdout {
                            libc::dup2(libc::STDOUT_FILENO, libc::STDERR_FILENO);
                        }
                        Ok(())
                    });
                }

                match command.spawn() {
                    Ok(child) => previous_command = Some(child),
                    Err(e) => {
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

    for mut child in children {
        let _ = child.wait();
    }

    ExecOutcome::Status(exit_code)
}
