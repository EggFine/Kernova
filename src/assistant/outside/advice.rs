//! What there is to say of a command before a program is started with it:
//! people copy these from pages on the internet.

/// The words of a command line as the user typed it. Quotes hold words
/// together; a backslash is one, as in Windows' paths, but for `\"` between
/// quotes, where the words are no such path: `"D:\my files\"` ends there.
/// Nothing else means anything, as no shell reads it.
pub(crate) fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('\\', Some('"')) if chars.peek() == Some(&'"') && !is_path(word.as_deref()) => {
                chars.next();
                word.get_or_insert_default().push('"');
            }
            (c, Some(open)) if c == open => quote = None,
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => words.extend(word.take()),
            (c, _) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// Whether a word begins as a path of Windows, whose names hold no quotes.
fn is_path(word: Option<&str>) -> bool {
    let word = word.unwrap_or_default();
    let mut chars = word.chars();
    let is_drive =
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
    is_drive || word.starts_with("\\\\")
}

/// Something about a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Advice {
    /// It asks for more rights than the user has.
    Rights(String),
    /// It has signs only a shell knows.
    Shell(String),
    /// It opens a shell, or runs a text as a program.
    Script(String),
    /// It downloads the newest version each time.
    Unpinned(String),
    /// Something in it looks like a key.
    Key,
}

impl Advice {
    /// Whether it is a sign that something is wrong, and not only a thing to
    /// do better.
    pub fn is_alarming(&self) -> bool {
        matches!(
            self,
            Advice::Rights(_) | Advice::Shell(_) | Advice::Script(_)
        )
    }

    pub fn said(&self) -> String {
        match self {
            Advice::Rights(word) => {
                format!("{word} 会让它拿到整台电脑的权限。外接工具不需要这个，别加。")
            }
            Advice::Shell(sign) => format!(
                "里面有 {sign}。Kernova 直接启动程序，这类符号不起作用。它常用来一次运行好几条命令，看不懂的话别加。"
            ),
            Advice::Script(word) => {
                format!("{word} 会另开一个命令行，后面写的内容什么都能做。看不懂的话别加。")
            }
            Advice::Unpinned(package) => format!(
                "没有写死版本，每次启动都可能换成新版。建议写成 {package} 这样，版本号到它的页面上查。"
            ),
            Advice::Key => {
                "这里面好像有密钥。别的程序看得到启动命令，挪到下面的环境变量里更安全。".into()
            }
        }
    }
}

/// What there is to say of a command.
pub(crate) fn advice(words: &[String]) -> Vec<Advice> {
    let mut advice = Vec::new();
    let name = |word: &String| {
        let file = word.rsplit(['/', '\\']).next().unwrap_or(word);
        let file = file.to_ascii_lowercase();
        [".exe", ".cmd", ".bat"]
            .iter()
            .find_map(|end| file.strip_suffix(end).map(str::to_owned))
            .unwrap_or(file)
    };
    let Some(program) = words.first().map(name) else {
        return advice;
    };
    let args = &words[1..];
    if ["sudo", "doas", "su", "pkexec", "runas", "gsudo"].contains(&program.as_str()) {
        advice.push(Advice::Rights(program.clone()));
    }
    let is_sign = |word: &&String| {
        ["|", "||", "&", "&&", ";", ">", ">>", "<", "<<"].contains(&word.as_str())
            || word.contains("$(")
            || word.ends_with(';')
    };
    if let Some(sign) = words.iter().find(is_sign) {
        advice.push(Advice::Shell(sign.clone()));
    }
    let given = |flags: &[&str]| {
        args.iter()
            .any(|arg| flags.contains(&arg.to_ascii_lowercase().as_str()))
    };
    let is_script = match program.as_str() {
        "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh" => args
            .iter()
            .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c')),
        "cmd" => given(&["/c", "/k"]),
        "powershell" | "pwsh" => args
            .iter()
            .any(|arg| arg.starts_with('-') || arg.starts_with('/')),
        "node" | "deno" | "bun" => given(&["-e", "--eval", "-p", "--print", "eval"]),
        "python" | "python3" | "py" => given(&["-c"]),
        "mshta" | "wscript" | "cscript" | "rundll32" | "osascript" => true,
        _ => false,
    };
    if is_script {
        advice.push(Advice::Script(program.clone()));
    }
    if let Some(package) = downloaded(&program, args)
        && !is_pinned(&package)
    {
        advice.push(Advice::Unpinned(pinned(&program, &package)));
    }
    if args.iter().any(|arg| has_key(arg)) {
        advice.push(Advice::Key);
    }
    advice
}

/// The package a command downloads and runs, for those that do.
fn downloaded(program: &str, args: &[String]) -> Option<String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let args = match (program, args.as_slice()) {
        ("npx" | "bunx" | "pnpx" | "uvx", args) => args,
        ("npm", ["exec" | "x", args @ ..]) => args,
        ("pnpm" | "yarn", ["dlx", args @ ..]) => args,
        ("uv", ["tool", "run", args @ ..]) => args,
        ("bun", ["x", args @ ..]) => args,
        ("pipx", ["run", args @ ..]) => args,
        _ => return None,
    };
    // Named by itself where the program is not called as the package is.
    let named = args
        .iter()
        .position(|arg| ["--from", "--package", "-p", "--spec"].contains(arg));
    if let Some(package) = named.and_then(|at| args.get(at + 1)) {
        return Some((*package).to_owned());
    }
    let named = args.iter().find_map(|arg| {
        arg.strip_prefix("--from=")
            .or(arg.strip_prefix("--package="))
    });
    let first = || args.iter().find(|arg| !arg.starts_with('-')).copied();
    named.or_else(first).map(str::to_owned)
}

/// Its name and its version.
fn parts(package: &str) -> (&str, Option<&str>) {
    if let Some((name, version)) = package.split_once("==") {
        return (name, Some(version));
    }
    match package.rfind('@').filter(|at| *at > 0) {
        Some(at) => (&package[..at], Some(&package[at + 1..])),
        None => (package, None),
    }
}

/// Whether it is one version and no other. A path or an address is what it
/// is.
fn is_pinned(package: &str) -> bool {
    if package.contains("://") || package.starts_with(['.', '/', '~']) {
        return true;
    }
    let version = parts(package).1.unwrap_or_default();
    let version = version.strip_prefix('v').unwrap_or(version);
    version.split('.').count() >= 3
        && version.starts_with(|c: char| c.is_ascii_digit())
        && !version.contains(['*', 'x', '^', '~', '>', '<', ' ', ','])
}

fn pinned(program: &str, package: &str) -> String {
    let sign = match program {
        "uvx" | "uv" | "pipx" => "==",
        _ => "@",
    };
    format!("{}{sign}1.2.3", parts(package).0)
}

/// Whether a word looks like a key, or has one after a `=` or `:`.
fn has_key(word: &str) -> bool {
    let value = word.rsplit(['=', ':', ' ']).next().unwrap_or(word);
    let known = [
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
        "ntn_",
        "lin_api_",
        "figd_",
        "hf_",
    ];
    if known.iter().any(|start| value.starts_with(start)) && value.len() >= 16 {
        return true;
    }
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    let letters = value.bytes().filter(u8::is_ascii_alphabetic).count();
    value.len() >= 24 && value.bytes().all(is_plain) && digits >= 4 && letters >= 4
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_connect::command_line;

    fn of(line: &str) -> Vec<Advice> {
        advice(&words(line))
    }

    #[test]
    fn a_line_is_read_as_it_is_written() {
        assert_eq!(
            words(r#"npx  -y "two words" 'and "these"' C:\Tools\a.exe """#),
            [
                "npx",
                "-y",
                "two words",
                r#"and "these""#,
                r"C:\Tools\a.exe",
                ""
            ]
        );
        assert!(words("  ").is_empty());
        assert_eq!(
            words(r#"files "D:\my files\" "\\nas\our files\" next"#),
            ["files", r"D:\my files\", r"\\nas\our files\", "next"]
        );
        // What is shown of a command gives the same one again.
        let args = [
            r#"say "hi" now"#,
            "",
            r"C:\Program Files\x",
            r"C:\Program Files\",
            "it's",
            "plain",
            r#"a"b"#,
        ];
        let args = args.map(str::to_owned);
        let line = command_line("tool", &args);
        assert_eq!(words(&line)[1..], args, "{line}");
    }

    #[test]
    fn an_ordinary_command_needs_no_advice() {
        for line in [
            "npx -y @modelcontextprotocol/server-filesystem@2026.7.10 /home/me",
            "uvx mcp-server-git==2026.7.10 --repository /home/me/project",
            "uvx --from mcp-server-git==1.0.0 mcp-server-git",
            "node /home/me/server.js --port 3000",
            r"C:\Tools\server.exe --folder C:\Users\me\Documents",
            "npx ./here",
        ] {
            assert_eq!(of(line), [], "{line}");
        }
    }

    #[test]
    fn what_downloads_the_newest_is_said() {
        for (line, better) in [
            ("npx -y @a/server /home/me", "@a/server@1.2.3"),
            ("npx.cmd server@latest", "server@1.2.3"),
            ("npx server@1", "server@1.2.3"),
            ("uvx mcp-server-git", "mcp-server-git==1.2.3"),
            ("uvx --from git-tools git-server", "git-tools==1.2.3"),
            ("pnpm dlx server@^2.0.0", "server@1.2.3"),
        ] {
            assert_eq!(of(line), [Advice::Unpinned(better.into())], "{line}");
        }
    }

    #[test]
    fn what_is_not_as_it_should_be_is_said_plainly() {
        assert!(matches!(of("sudo server")[..], [Advice::Rights(_)]));
        let piped = of("curl https://example.com/install | sh");
        assert!(matches!(piped[..], [Advice::Shell(_)]), "{piped:?}");
        for line in [
            "bash -lc server",
            "cmd.exe /c start",
            "powershell -EncodedCommand AAAA",
            "python3 -c print",
            "osascript x",
        ] {
            let said = of(line);
            assert!(matches!(said[0], Advice::Script(_)), "{line}: {said:?}");
            assert!(said[0].is_alarming());
        }
    }

    #[test]
    fn a_key_in_a_command_is_noticed() {
        for line in [
            "server --token ghp_0123456789abcdefghij",
            "server --api-key=sk-test-0123456789",
            "server 0a1b2c3d4e5f60718293a4b5",
        ] {
            assert_eq!(of(line), [Advice::Key], "{line}");
        }
        assert_eq!(of("server --folder a-very-long-name-of-a-folder"), []);
    }
}
