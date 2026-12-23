//! Child processes. `foreign/system.rs` starts them, and arguments go to the
//! program as they are, with no shell to read them.

use super::foreign::{self, Process};
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, PipeReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Status {
    raw: i32,
}

impl Status {
    /// The exit code, or `None` if a signal ended the process.
    pub fn code(self) -> Option<i32> {
        if self.raw & 0x7f == 0 {
            Some((self.raw >> 8) & 0xff)
        } else {
            None
        }
    }

    pub fn success(self) -> bool {
        self.code() == Some(0)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code() {
            Some(code) => write!(f, "exit status: {code}"),
            None => write!(f, "signal: {}", self.raw & 0x7f),
        }
    }
}

pub struct Output {
    pub status: Status,
    pub stdout: Vec<u8>,
}

/// A foreign function's result, which is an `errno` if it is below zero.
fn check(result: i32) -> io::Result<i32> {
    if result < 0 {
        Err(io::Error::from_raw_os_error(result.wrapping_neg()))
    } else {
        Ok(result)
    }
}

/// The program and its arguments, with a zero byte after each.
fn words(program: &OsStr, arguments: &[&OsStr]) -> io::Result<Vec<u8>> {
    let mut words = Vec::new();
    for word in [program].iter().chain(arguments) {
        let word = word.as_bytes();
        if word.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "nul byte found in provided data".to_owned(),
            ));
        }
        words.extend_from_slice(word);
        words.push(0);
    }
    Ok(words)
}

fn wait(process: &mut Process) -> io::Result<Status> {
    let raw = check(foreign::wait_process(process))?;
    Ok(Status { raw })
}

/// Runs a program on this process's own terminal and waits for it.
pub fn status(program: &OsStr, arguments: &[&OsStr]) -> io::Result<Status> {
    let mut process = foreign::start_process(&words(program, arguments)?);
    check(foreign::start_result(&process))?;
    wait(&mut process)
}

/// Runs a program and collects what it prints.
pub fn output(program: &str, arguments: &[&str]) -> io::Result<Output> {
    let arguments: Vec<&OsStr> = arguments.iter().map(|word| OsStr::new(*word)).collect();
    let mut reader = OutputReader::spawn(program, &arguments)?;
    let mut stdout = Vec::new();
    reader.pipe.read_to_end(&mut stdout)?;
    let status = wait(&mut reader.child)?;
    Ok(Output { status, stdout })
}

/// Streams a program's output. The end is an error if the program failed.
pub struct OutputReader {
    // Fields drop in order, so the child dies before its pipe closes.
    child: Process,
    pipe: PipeReader,
    program: String,
}

impl OutputReader {
    pub fn spawn(program: &str, arguments: &[&OsStr]) -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        let words = words(OsStr::new(program), arguments)?;
        let child = foreign::start_process_into(&words, writer.as_raw_fd());
        check(foreign::start_result(&child))?;
        drop(writer);
        Ok(Self {
            child,
            pipe: reader,
            program: program.to_owned(),
        })
    }
}

impl Read for OutputReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.pipe.read(buffer)?;
        if count == 0 && !buffer.is_empty() {
            let status = wait(&mut self.child)?;
            if !status.success() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} failed with {status}", self.program),
                ));
            }
        }
        Ok(count)
    }
}
