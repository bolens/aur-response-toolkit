//! The only code here that Rattle doesn't compile or prove.
//!
//! Rattle can't start a process or read the local time zone, so rustc builds
//! this file and links it in. Every function is safe to call with any
//! arguments, which is all that the proof of the rest assumes of it. A result
//! below zero is an `errno`, negated.

#[cfg(feature = "rattle")]
mod cpu;

use std::ffi::OsStr;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};

const EBADF: i32 = 9;
const EINVAL: i32 = 22;

/// C's `struct tm`, as glibc and musl lay it out on Linux.
#[repr(C)]
struct BrokenDown {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    week_day: i32,
    year_day: i32,
    daylight: i32,
    offset: i64,
    zone: usize,
}

unsafe extern "C" {
    fn localtime_r(time: &i64, result: &mut BrokenDown) -> usize;
}

/// Writes the year, month, day, hour, minute, second and offset from UTC in
/// seconds, as far as `parts` has room. It is the epoch in UTC if libc can't
/// tell.
pub fn local_time(seconds: i64, parts: &mut [i64]) {
    let mut local = BrokenDown {
        second: 0,
        minute: 0,
        hour: 0,
        day: 1,
        month: 0,
        year: 70,
        week_day: 4,
        year_day: 0,
        daylight: 0,
        offset: 0,
        zone: 0,
    };
    // SAFETY: both pointers come from live references of the C types, and a
    // failed call leaves `local` as it is.
    unsafe {
        localtime_r(&seconds, &mut local);
    }
    let values = [
        i64::from(local.year) + 1900,
        i64::from(local.month) + 1,
        i64::from(local.day),
        i64::from(local.hour),
        i64::from(local.minute),
        i64::from(local.second),
        local.offset,
    ];
    for (part, value) in parts.iter_mut().zip(values) {
        *part = value;
    }
}

fn code_of(error: &io::Error) -> i32 {
    -error.raw_os_error().unwrap_or(EINVAL)
}

fn duplicate(descriptor: i32) -> io::Result<OwnedFd> {
    if descriptor < 0 {
        return Err(io::Error::from_raw_os_error(EBADF));
    }
    // SAFETY: the borrow ends with this call, which fails if nothing is open.
    unsafe { BorrowedFd::borrow_raw(descriptor) }.try_clone_to_owned()
}

/// A process that nobody may have waited for yet. A drop kills it.
pub struct Process {
    started: io::Result<Child>,
    reaped: bool,
}

fn start(arguments: &[u8], output: Option<i32>) -> io::Result<Child> {
    let mut words = arguments
        .split_inclusive(|byte| *byte == 0)
        .map(|word| OsStr::from_bytes(word.strip_suffix(&[0]).unwrap_or(word)));
    let program = words
        .next()
        .ok_or_else(|| io::Error::from_raw_os_error(EINVAL))?;
    let mut command = Command::new(program);
    command.args(words);
    if let Some(output) = output {
        command
            .stdin(Stdio::null())
            .stdout(duplicate(output)?)
            .stderr(Stdio::null());
    }
    command.spawn()
}

/// Starts a program on this process's own terminal. Each argument ends with a
/// zero byte, and the first is the program's name.
pub fn start_process(arguments: &[u8]) -> Process {
    Process {
        started: start(arguments, None),
        reaped: false,
    }
}

/// Starts a program that writes to this descriptor, with no input or errors.
pub fn start_process_into(arguments: &[u8], output: i32) -> Process {
    Process {
        started: start(arguments, Some(output)),
        reaped: false,
    }
}

/// 0 if the process started.
pub fn start_result(process: &Process) -> i32 {
    process.started.as_ref().err().map_or(0, code_of)
}

/// Waits for the end, and gives the status as `waitpid` does. It may be called
/// again.
pub fn wait_process(process: &mut Process) -> i32 {
    match &mut process.started {
        Ok(child) => match child.wait() {
            Ok(status) => {
                process.reaped = true;
                status.into_raw()
            }
            Err(error) => code_of(&error),
        },
        Err(error) => code_of(error),
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let (Ok(child), false) = (&mut self.started, self.reaped) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
