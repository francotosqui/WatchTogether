//! Running other programs, behind a trait so tests never start one.

use std::process::{Command, Stdio};

pub trait CommandRunner: Send + Sync {
    /// Runs with this process's output; whether it succeeded.
    fn run(&self, program: &str, arguments: &[&str]) -> std::io::Result<bool>;
    /// Its standard output, or `None` when it failed.
    fn read(&self, program: &str, arguments: &[&str]) -> std::io::Result<Option<String>>;
}

pub struct System;

impl CommandRunner for System {
    fn run(&self, program: &str, arguments: &[&str]) -> std::io::Result<bool> {
        Ok(Command::new(program).args(arguments).status()?.success())
    }

    fn read(&self, program: &str, arguments: &[&str]) -> std::io::Result<Option<String>> {
        let output = Command::new(program)
            .args(arguments)
            .stderr(Stdio::null())
            .output()?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
    }
}
