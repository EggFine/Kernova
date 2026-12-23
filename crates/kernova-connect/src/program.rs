//! Programs on this computer that serve MCP: finding one, starting it with
//! little of Kernova's own surroundings, and ending it with all it started.
//!
//! Such a program runs as the user and may do what they may. What is done
//! here keeps it from being started in another way than the user read it,
//! and from staying when Kernova goes; it is no cage.

use crate::problem::{Problem, ProblemKind};
use kernova_ai::Key;
use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A program as the user added it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Its name, such as `npx`, or its whole path.
    pub command: String,
    pub args: Vec<String>,
    /// What it finds in its environment.
    pub env: Vec<(String, String)>,
    /// The same for keys.
    pub keys: Vec<(String, Key)>,
}

/// What a program gets of Kernova's own environment: what the system and
/// its tools need to work at all. The rest may hold what is none of its
/// business, such as keys for other programs.
#[cfg(windows)]
const PASSED_ON: [&str; 24] = [
    "ALLUSERSPROFILE",
    "APPDATA",
    "COMPUTERNAME",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LOCALAPPDATA",
    "NO_PROXY",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];
#[cfg(not(windows))]
const PASSED_ON: [&str; 20] = [
    "DBUS_SESSION_BUS_ADDRESS",
    "HOME",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LOGNAME",
    "NO_PROXY",
    "SHELL",
    "TERM",
    "TMPDIR",
    "TZ",
    "USER",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "https_proxy",
    "http_proxy",
];

impl Program {
    /// How it is started: straight, with no shell to read more into its
    /// words, in the user's own folder.
    fn command(&self) -> Result<Command, Problem> {
        let paths = search_paths();
        let program = find(self.command.trim(), &paths).ok_or(ProblemKind::NoProgram)?;
        // Windows runs a batch file, such as `npx.cmd`, with a shell all the
        // same. `Command` then writes the arguments so that it reads none of
        // them as an order, and refuses what cannot be written so.
        let mut command = Command::new(program);
        command.args(&self.args).env_clear();
        for name in PASSED_ON {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
        if let Ok(paths) = env::join_paths(&paths) {
            command.env("PATH", paths);
        }
        command.envs(self.env.iter().map(|(name, value)| (name, value)));
        let keys = self.keys.iter();
        command.envs(keys.map(|(name, key)| (name, key.expose())));
        if let Some(home) = env::home_dir().filter(|home| home.is_dir()) {
            command.current_dir(home);
        }
        Ok(command)
    }

    /// Starts it, with its input and output open to talk through.
    pub(crate) fn start(&self) -> Result<Running, Problem> {
        let mut command = self.command()?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        own_group(&mut command);
        let child = command.spawn().map_err(|error| {
            let kind = match error.kind() {
                io::ErrorKind::NotFound => ProblemKind::NoProgram,
                io::ErrorKind::InvalidInput => ProblemKind::BadWords,
                _ => ProblemKind::NotStarted,
            };
            Problem::from(kind).saying(&error.to_string(), &[])
        })?;
        Ok(Running {
            group: Group::of(&child),
            child,
            has_ended: false,
        })
    }
}

/// Where programs are looked for: where the system says, and where those of
/// the user's own usually are, of which an app that was not started from a
/// terminal may know nothing.
fn search_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).collect())
        .unwrap_or_default();
    if cfg!(unix) {
        paths.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    }
    if let Some(home) = env::home_dir() {
        let own = [
            ".local/bin",
            ".cargo/bin",
            ".bun/bin",
            ".deno/bin",
            ".volta/bin",
        ];
        paths.extend(own.map(|folder| home.join(folder)));
    }
    // An empty one stands for the folder Kernova happens to be in.
    let mut found = Vec::new();
    for path in paths {
        if path.is_absolute() && !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// The file a command names: a whole path, or a name in one of `paths`.
fn find(command: &str, paths: &[PathBuf]) -> Option<PathBuf> {
    let named = Path::new(command);
    if command.is_empty() {
        return None;
    }
    if named.is_absolute() {
        return runnable(named);
    }
    // Neither `./tool` nor `tools/tool`: there is no folder they are in.
    if named.components().count() != 1 || command.contains(['/', '\\']) {
        return None;
    }
    paths.iter().find_map(|path| runnable(&path.join(named)))
}

/// `path`, if a program can be started from it; on Windows with the ending
/// it has there, which one leaves out.
#[cfg(windows)]
fn runnable(path: &Path) -> Option<PathBuf> {
    let endings = env::var_os("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into());
    let endings = endings.to_string_lossy().to_lowercase();
    // The others are for programs of their own to run.
    let mut endings = endings
        .split(';')
        .filter(|ending| matches!(*ending, ".com" | ".exe" | ".bat" | ".cmd"));
    let ending = path
        .extension()
        .map(|it| format!(".{}", it.to_string_lossy()).to_lowercase());
    if ending.is_some_and(|ending| endings.clone().any(|it| it == ending)) {
        return path.is_file().then(|| path.to_owned());
    }
    endings.find_map(|ending| {
        let mut whole = std::ffi::OsString::from(path);
        whole.push(ending);
        Some(PathBuf::from(whole)).filter(|path| path.is_file())
    })
}

#[cfg(unix)]
fn runnable(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let about = path.metadata().ok()?;
    let runs = about.is_file() && about.permissions().mode() & 0o111 != 0;
    runs.then(|| path.to_owned())
}

/// A program that was started, with all it starts itself.
pub(crate) struct Running {
    pub(crate) child: Child,
    group: Group,
    has_ended: bool,
}

impl Running {
    /// Ends it: its input is closed by now, which asks it to go by itself.
    /// After `patience` it is made to, and whatever it leaves behind is.
    pub(crate) fn end(&mut self, patience: Duration) {
        if !self.goes_within(patience) {
            self.group.ask_to_end();
            self.goes_within(patience / 4);
        }
        self.group.end();
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.has_ended = true;
    }

    fn goes_within(&mut self, patience: Duration) -> bool {
        let until = Instant::now() + patience;
        loop {
            match self.child.try_wait() {
                Ok(None) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => return false,
                _ => return true,
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.has_ended {
            self.end(Duration::ZERO);
        }
    }
}

#[cfg(unix)]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

/// The process group of a program that leads its own, which those it starts
/// are in too.
#[cfg(unix)]
struct Group(i32);

#[cfg(unix)]
impl Group {
    fn of(child: &Child) -> Self {
        Group(child.id() as i32)
    }

    fn ask_to_end(&self) {
        self.signal(15);
    }

    fn end(&self) {
        self.signal(9);
    }

    fn signal(&self, signal: i32) {
        unsafe extern "C" {
            safe fn kill(pid: i32, signal: i32) -> i32;
        }
        // Never 0 or 1, which mean one's own group and every process.
        if self.0 > 1 {
            kill(-self.0, signal);
        }
    }
}

#[cfg(windows)]
fn own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// The job object of a program, which those it starts are in too. The
/// system ends them all when it is closed, also when Kernova is gone
/// without having closed it.
#[cfg(windows)]
struct Group(Option<std::os::windows::io::OwnedHandle>);

#[cfg(windows)]
impl Group {
    fn of(child: &Child) -> Self {
        use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        // SAFETY: the job is created here, unnamed and with the default
        // access, and owned by the handle made of it. The limits are a plain
        // structure of zeroes but for the one flag, given with its size, and
        // the child's handle is open for as long as `child` is borrowed.
        let job = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Group(None);
            }
            let job = OwnedHandle::from_raw_handle(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let limited = SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            let assigned = AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle());
            (limited != 0 && assigned != 0).then_some(job)
        };
        Group(job)
    }

    /// Nothing is asked: there is no way to ask one without a window.
    fn ask_to_end(&self) {}

    fn end(&mut self) {
        self.0 = None;
    }
}

/// The words of a command as one line, for people to read.
pub fn command_line(command: &str, args: &[String]) -> String {
    let quoted = |word: &str| match word.is_empty() || word.contains([' ', '\t', '"', '\'']) {
        true => format!("\"{}\"", word.replace('"', "\\\"")),
        false => word.to_owned(),
    };
    let words = std::iter::once(command).chain(args.iter().map(String::as_str));
    words.map(quoted).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_where_the_system_looks() {
        let folder = env::temp_dir().join(format!("kernova-find-{}", std::process::id()));
        let (first, second) = (folder.join("一"), folder.join("two words"));
        let name = if cfg!(windows) { "tool.cmd" } else { "tool" };
        for folder in [&first, &second] {
            std::fs::create_dir_all(folder).unwrap();
        }
        // One that cannot be run is passed over.
        std::fs::write(first.join("tool.txt"), "").unwrap();
        std::fs::write(second.join(name), "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::write(first.join("tool"), "").unwrap();
            let runs = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(second.join("tool"), runs).unwrap();
        }
        let paths = [first, second.clone()];
        assert_eq!(find("tool", &paths), Some(second.join(name)));
        assert_eq!(find("tool.txt", &paths), None);
        let whole = second.join("tool");
        assert_eq!(find(whole.to_str().unwrap(), &[]), Some(second.join(name)));
        for elsewhere in ["./tool", "two words/tool", "../tool", "no-tool", ""] {
            assert_eq!(find(elsewhere, &paths), None, "{elsewhere}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_command_is_shown_as_one_line() {
        let args = ["-y", "@scope/tool@1.2.3", "/my files", ""].map(str::to_owned);
        assert_eq!(
            command_line("npx", &args),
            r#"npx -y @scope/tool@1.2.3 "/my files" """#
        );
    }
}
