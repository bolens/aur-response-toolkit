//! Child processes, through libc's `posix_spawnp`.
//!
//! Rattle's standard library cannot start a process. Arguments go to the
//! program as they are, and no shell reads them.

use std::env;
use std::ffi::{CString, OsStr};
use std::fmt;
use std::io::{self, PipeReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;

const SIGKILL: i32 = 9;
const SIGPIPE: i32 = 13;
const EINTR: i32 = 4;
const SPAWN_SET_SIGNAL_DEFAULTS: i16 = 4;
const SPAWN_SET_SIGNAL_MASK: i16 = 8;

/// Room for libc's opaque types, which need at most 336 bytes in glibc and musl.
#[repr(C)]
struct Opaque {
    words: [u64; 64],
}

impl Opaque {
    fn new() -> Self {
        Self { words: [0; 64] }
    }
}

unsafe extern "C" {
    fn posix_spawnp(
        pid: &mut i32,
        file: *const u8,
        actions: &Opaque,
        attributes: &Opaque,
        arguments: *const *const u8,
        environment: *const *const u8,
    ) -> i32;
    fn posix_spawn_file_actions_init(actions: &mut Opaque) -> i32;
    fn posix_spawn_file_actions_destroy(actions: &mut Opaque) -> i32;
    fn posix_spawn_file_actions_adddup2(actions: &mut Opaque, from: i32, to: i32) -> i32;
    fn posix_spawn_file_actions_addopen(
        actions: &mut Opaque,
        descriptor: i32,
        path: *const u8,
        flags: i32,
        mode: u32,
    ) -> i32;
    fn posix_spawnattr_init(attributes: &mut Opaque) -> i32;
    fn posix_spawnattr_destroy(attributes: &mut Opaque) -> i32;
    fn posix_spawnattr_setflags(attributes: &mut Opaque, flags: i16) -> i32;
    fn posix_spawnattr_setsigdefault(attributes: &mut Opaque, signals: &Opaque) -> i32;
    fn posix_spawnattr_setsigmask(attributes: &mut Opaque, signals: &Opaque) -> i32;
    fn sigemptyset(signals: &mut Opaque) -> i32;
    fn sigaddset(signals: &mut Opaque, signal: i32) -> i32;
    fn waitpid(pid: i32, status: &mut i32, options: i32) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn __errno_location() -> *const i32;
}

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

/// A process that nobody has waited for yet. A drop kills it.
struct Child {
    pid: i32,
    status: Option<Status>,
}

impl Child {
    fn wait(&mut self) -> io::Result<Status> {
        if let Some(status) = self.status {
            return Ok(status);
        }
        let mut raw = 0;
        loop {
            // SAFETY: `raw` is a live `int`, and `pid` is an unreaped child.
            let result = unsafe { waitpid(self.pid, &mut raw, 0) };
            if result == self.pid {
                break;
            }
            // SAFETY: libc's `errno` is always readable on its own thread.
            let error = unsafe { *__errno_location() };
            if error != EINTR {
                return Err(io::Error::from_raw_os_error(error));
            }
        }
        let status = Status { raw };
        self.status = Some(status);
        Ok(status)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.status.is_none() {
            // SAFETY: an unreaped child keeps its number, so this is no other process.
            unsafe {
                kill(self.pid, SIGKILL);
            }
            let _ = self.wait();
        }
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result))
    }
}

fn c_string(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes.to_vec()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "nul byte found in provided data".to_owned(),
        )
    })
}

fn pointers(strings: &[CString]) -> Vec<*const u8> {
    let mut pointers = Vec::new();
    for string in strings {
        pointers.push(string.as_ptr().cast::<u8>());
    }
    pointers.push(std::ptr::null());
    pointers
}

/// Starts a program. If its output goes to a pipe, it gets no input or errors.
fn spawn(program: &OsStr, arguments: &[&OsStr], pipe: Option<i32>) -> io::Result<Child> {
    let program = c_string(program.as_bytes())?;
    let mut argument_strings = vec![program.clone()];
    for argument in arguments {
        argument_strings.push(c_string(argument.as_bytes())?);
    }
    let mut environment_strings = Vec::new();
    for (name, value) in env::vars_os() {
        let mut entry = name.as_bytes().to_vec();
        entry.push(b'=');
        entry.extend_from_slice(value.as_bytes());
        environment_strings.push(c_string(&entry)?);
    }
    let argument_pointers = pointers(&argument_strings);
    let environment_pointers = pointers(&environment_strings);
    let mut actions = Opaque::new();
    let mut attributes = Opaque::new();
    let mut pid = 0;
    // SAFETY: each object is initialized before use and destroyed once. The
    // strings and both null-terminated arrays outlive the call that reads them.
    unsafe {
        check(posix_spawn_file_actions_init(&mut actions))?;
        if let Err(error) = check(posix_spawnattr_init(&mut attributes)) {
            posix_spawn_file_actions_destroy(&mut actions);
            return Err(error);
        }
        let result = prepare(&mut actions, &mut attributes, pipe).and_then(|()| {
            check(posix_spawnp(
                &mut pid,
                program.as_ptr().cast::<u8>(),
                &actions,
                &attributes,
                argument_pointers.as_ptr(),
                environment_pointers.as_ptr(),
            ))
        });
        posix_spawnattr_destroy(&mut attributes);
        posix_spawn_file_actions_destroy(&mut actions);
        result?;
    }
    Ok(Child { pid, status: None })
}

/// # Safety
/// Both objects must be initialized.
unsafe fn prepare(
    actions: &mut Opaque,
    attributes: &mut Opaque,
    pipe: Option<i32>,
) -> io::Result<()> {
    let mut defaults = Opaque::new();
    let mut mask = Opaque::new();
    // SAFETY: the caller initialized both objects, the sets are as large as
    // `sigset_t`, and the path is a static C string.
    unsafe {
        // This process ignores SIGPIPE, which a child would inherit.
        sigemptyset(&mut defaults);
        sigaddset(&mut defaults, SIGPIPE);
        sigemptyset(&mut mask);
        check(posix_spawnattr_setsigdefault(attributes, &defaults))?;
        check(posix_spawnattr_setsigmask(attributes, &mask))?;
        check(posix_spawnattr_setflags(
            attributes,
            SPAWN_SET_SIGNAL_DEFAULTS | SPAWN_SET_SIGNAL_MASK,
        ))?;
        if let Some(pipe) = pipe {
            let null = c"/dev/null".as_ptr().cast::<u8>();
            check(posix_spawn_file_actions_adddup2(actions, pipe, 1))?;
            check(posix_spawn_file_actions_addopen(actions, 0, null, 0, 0))?;
            check(posix_spawn_file_actions_addopen(actions, 2, null, 1, 0))?;
        }
    }
    Ok(())
}

/// Runs a program on this process's own terminal and waits for it.
pub fn status(program: &OsStr, arguments: &[&OsStr]) -> io::Result<Status> {
    spawn(program, arguments, None)?.wait()
}

/// Runs a program and collects what it prints.
pub fn output(program: &str, arguments: &[&str]) -> io::Result<Output> {
    let mut words: Vec<&OsStr> = Vec::new();
    for argument in arguments {
        words.push(OsStr::new(*argument));
    }
    let mut reader = OutputReader::spawn(program, &words)?;
    let mut stdout = Vec::new();
    reader.pipe.read_to_end(&mut stdout)?;
    let status = reader.child.wait()?;
    Ok(Output { status, stdout })
}

/// Streams a program's output. The end is an error if the program failed.
pub struct OutputReader {
    // Fields drop in order, so the child dies before its pipe closes.
    child: Child,
    pipe: PipeReader,
    program: String,
}

impl OutputReader {
    pub fn spawn(program: &str, arguments: &[&OsStr]) -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        let child = spawn(OsStr::new(program), arguments, Some(writer.as_raw_fd()))?;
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
            let status = self.child.wait()?;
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
