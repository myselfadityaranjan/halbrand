//! Programs that start another one: here, in a project, in a container or on another machine.

use std::borrow::Cow;

use super::programs::Words;

/// A program that starts another one, as `sudo` and `uv run` do.
pub struct Launcher {
    name: &'static str,
    /// One of these must come first. Empty if the other program follows at once.
    verbs: &'static [&'static str],
    /// Options that take the next word as their value.
    values: &'static [&'static str],
    /// How many words stand between the options and the other program.
    skipped: usize,
}

const fn launcher(name: &'static str, verbs: Words, values: Words) -> Launcher {
    Launcher {
        name,
        verbs,
        values,
        skipped: 0,
    }
}

/// A launcher with this many words between its options and the other program.
const fn skipping(name: &'static str, skipped: usize) -> Launcher {
    Launcher {
        skipped,
        ..launcher(name, &[], &[])
    }
}

/// Programs that start another one as it is.
pub const WRAPPERS: [Launcher; 27] = [
    launcher("arch", &[], &[]),
    launcher("builtin", &[], &[]),
    launcher("caffeinate", &[], &["-t", "-w"]),
    launcher("command", &[], &[]),
    launcher("doas", &[], &["-C", "-u"]),
    launcher("dotenv", &["run"], &["-f", "--file"]),
    launcher("env", &[], &["-u", "-C", "--unset", "--chdir"]),
    launcher("exec", &[], &["-a"]),
    launcher("fakeroot", &[], &["-b", "-i", "-l", "-s"]),
    launcher("ionice", &[], &["-c", "-n", "--class", "--classdata"]),
    launcher("nice", &[], &["-n", "--adjustment"]),
    launcher("nohup", &[], &[]),
    launcher("numactl", &[], &["-C", "-N", "-i", "-m", "-p"]),
    launcher("setsid", &[], &[]),
    launcher("sshpass", &[], &["-P", "-d", "-f", "-p"]),
    launcher(
        "stdbuf",
        &[],
        &["-i", "-o", "-e", "--input", "--output", "--error"],
    ),
    launcher(
        "strace",
        &[],
        &[
            "-E", "-I", "-O", "-P", "-S", "-U", "-X", "-a", "-b", "-e", "-o", "-p", "-s", "-u",
        ],
    ),
    launcher(
        "sudo",
        &[],
        &[
            "-C", "-D", "-R", "-T", "-g", "-h", "-p", "-u", "--chdir", "--group", "--host",
            "--prompt", "--user",
        ],
    ),
    launcher("systemd-run", &[], &["-E", "-M", "-p", "-u"]),
    skipping("taskset", 1),
    launcher("time", &[], &["-f", "-o", "--format", "--output"]),
    Launcher {
        name: "timeout",
        verbs: &[],
        values: &["-k", "-s", "--kill-after", "--signal"],
        skipped: 1,
    },
    launcher("tini", &[], &["-e", "-p"]),
    launcher("unbuffer", &[], &[]),
    launcher("valgrind", &[], &[]),
    launcher(
        "xargs",
        &[],
        &[
            "-E",
            "-I",
            "-L",
            "-P",
            "-a",
            "-d",
            "-n",
            "-s",
            "--arg-file",
            "--delimiter",
            "--max-args",
            "--max-chars",
            "--max-procs",
            "--process-slot-var",
        ],
    ),
    launcher("xvfb-run", &[], &["-e", "-f", "-n", "-p", "-s"]),
];

const CONDA_VALUES: Words = &["-n", "--name", "-p", "--prefix", "--cwd"];
const UV_VALUES: Words = &[
    "-p",
    "--directory",
    "--env-file",
    "--extra",
    "--from",
    "--group",
    "--index-url",
    "--package",
    "--project",
    "--python",
    "--with",
    "--with-editable",
    "--with-requirements",
];

/// Programs that start another one inside a project.
pub const RUNNERS: [Launcher; 23] = [
    launcher("bun", &["x"], &[]),
    launcher("bundle", &["exec"], &[]),
    launcher("bunx", &[], &[]),
    launcher("conda", &["run"], CONDA_VALUES),
    launcher("hatch", &["run"], &["-e", "--env"]),
    launcher("mamba", &["run"], CONDA_VALUES),
    launcher("micromamba", &["run"], CONDA_VALUES),
    launcher("mise", &["exec", "x"], &[]),
    launcher("npm", &["exec", "x"], &["-p", "--package"]),
    launcher("npx", &[], &["-p", "--package"]),
    launcher("opam", &["exec"], &[]),
    launcher("pdm", &["run"], &["-p", "--project"]),
    launcher("pipenv", &["run"], &[]),
    launcher("pipx", &["run"], &["--spec"]),
    launcher(
        "pixi",
        &["run"],
        &["-e", "--environment", "--manifest-path"],
    ),
    launcher("pnpm", &["dlx", "exec"], &["-C", "-F", "--dir", "--filter"]),
    launcher(
        "poetry",
        &["run"],
        &["-C", "--directory", "-P", "--project"],
    ),
    launcher("pyenv", &["exec"], &[]),
    launcher("rbenv", &["exec"], &[]),
    launcher("rye", &["run"], &[]),
    launcher("uv", &["run"], UV_VALUES),
    launcher("uvx", &[], UV_VALUES),
    launcher("yarn", &["dlx", "exec"], &["--cwd"]),
];

/// The other program and its arguments, if `name` starts one here.
pub fn launched<'a>(
    launchers: &[Launcher],
    name: &str,
    arguments: &'a [String],
) -> Option<&'a [String]> {
    let launcher = launchers.iter().find(|launcher| launcher.name == name)?;
    let mut words = without_options(arguments, launcher.values);
    if !launcher.verbs.is_empty() {
        let (verb, after) = words.split_first()?;
        if !launcher.verbs.contains(&verb.as_str()) {
            return None;
        }
        words = without_options(after, launcher.values);
    }
    words.get(launcher.skipped..).filter(|w| !w.is_empty())
}

/// Skips the options in front, and the word behind each option in `values`.
pub fn without_options<'a>(mut words: &'a [String], values: &[&str]) -> &'a [String] {
    while let Some((first, after)) = words.split_first() {
        if !is_option(first) {
            break;
        }
        let taken = usize::from(takes_next(first, values)).min(after.len());
        words = &after[taken..];
    }
    words
}

/// Whether the value of an option is the next word. In a few letters behind one `-`, as in `-Eu`,
/// the value of the last one is.
fn takes_next(option: &str, values: &[&str]) -> bool {
    const MOST: usize = 4;
    let takes_value = |letter: char| values.contains(&&*format!("-{letter}"));
    let letters = option.strip_prefix('-').unwrap_or_default();
    let are_flags = letters.len() <= MOST && letters.chars().all(|c| c.is_ascii_alphanumeric());
    let first = letters.chars().position(takes_value).filter(|_| are_flags);
    values.contains(&option) || first.is_some_and(|at| at + 1 == letters.len())
}

pub fn is_option(word: &str) -> bool {
    word.starts_with(['-', '+'])
}

/// What a program starts in another place.
pub enum Inside<'a> {
    /// A program with its arguments, which no shell reads.
    Program(Cow<'a, [String]>),
    /// Text for a shell.
    Script(String),
    Several(Vec<Inside<'a>>),
}

/// Programs that start another one in a container, with the arguments of `docker`.
const CONTAINERS: [&str; 5] = [
    "docker",
    "docker-compose",
    "nerdctl",
    "podman",
    "podman-compose",
];
/// Their options with a value.
const CONTAINER_VALUES: Words = &[
    "-H",
    "-a",
    "-c",
    "-e",
    "-f",
    "-h",
    "-l",
    "-m",
    "-p",
    "-u",
    "-v",
    "-w",
    "--add-host",
    "--annotation",
    "--ansi",
    "--attach",
    "--blkio-weight",
    "--blkio-weight-device",
    "--cap-add",
    "--cap-drop",
    "--cgroup-parent",
    "--cgroupns",
    "--cidfile",
    "--config",
    "--context",
    "--cpu-period",
    "--cpu-quota",
    "--cpu-rt-period",
    "--cpu-rt-runtime",
    "--cpu-shares",
    "--cpus",
    "--cpuset-cpus",
    "--cpuset-mems",
    "--detach-keys",
    "--device",
    "--device-cgroup-rule",
    "--device-read-bps",
    "--device-read-iops",
    "--device-write-bps",
    "--device-write-iops",
    "--dns",
    "--dns-opt",
    "--dns-option",
    "--dns-search",
    "--domainname",
    "--entrypoint",
    "--env",
    "--env-file",
    "--env-from-file",
    "--expose",
    "--file",
    "--gpus",
    "--group-add",
    "--health-cmd",
    "--health-interval",
    "--health-retries",
    "--health-start-interval",
    "--health-start-period",
    "--health-timeout",
    "--host",
    "--hostname",
    "--index",
    "--ip",
    "--ip6",
    "--ipc",
    "--isolation",
    "--label",
    "--label-file",
    "--link",
    "--link-local-ip",
    "--log-driver",
    "--log-level",
    "--log-opt",
    "--mac-address",
    "--memory",
    "--memory-reservation",
    "--memory-swap",
    "--memory-swappiness",
    "--mount",
    "--name",
    "--net",
    "--net-alias",
    "--network",
    "--network-alias",
    "--oom-score-adj",
    "--parallel",
    "--pid",
    "--pids-limit",
    "--platform",
    "--profile",
    "--progress",
    "--project-directory",
    "--project-name",
    "--publish",
    "--pull",
    "--restart",
    "--runtime",
    "--security-opt",
    "--shm-size",
    "--stop-signal",
    "--stop-timeout",
    "--storage-opt",
    "--sysctl",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
    "--tmpfs",
    "--ulimit",
    "--user",
    "--userns",
    "--uts",
    "--volume",
    "--volume-driver",
    "--volumes-from",
    "--workdir",
];
const KUBECTL_VALUES: Words = &[
    "-c",
    "-f",
    "-n",
    "-s",
    "--as",
    "--cluster",
    "--container",
    "--context",
    "--filename",
    "--kubeconfig",
    "--namespace",
    "--pod-running-timeout",
    "--request-timeout",
    "--server",
    "--token",
    "--user",
];
const SSH_VALUES: Words = &[
    "-B", "-D", "-E", "-F", "-I", "-J", "-L", "-O", "-P", "-Q", "-R", "-S", "-W", "-b", "-c", "-e",
    "-i", "-l", "-m", "-o", "-p", "-w",
];
const SU_VALUES: Words = &["-G", "-g", "-s", "-w", "--group", "--shell", "--supp-group"];
const PARALLEL_VALUES: Words = &[
    "-I",
    "-L",
    "-N",
    "-P",
    "-S",
    "-a",
    "-j",
    "-n",
    "--arg-file",
    "--colsep",
    "--delay",
    "--jobs",
    "--joblog",
    "--max-args",
    "--results",
    "--retries",
    "--sshlogin",
    "--timeout",
    "--tmpdir",
    "--workdir",
];

/// What this program starts in another place, or `None` if it starts nothing there, or if its
/// arguments do not say what.
pub fn inside<'a>(name: &str, arguments: &'a [String]) -> Option<Inside<'a>> {
    let without = |values| without_options(arguments, values);
    match name {
        _ if CONTAINERS.contains(&name) => in_container(arguments),
        "kubectl" | "oc" => {
            let rest = after_verb(without(KUBECTL_VALUES), "exec")?;
            after_name(rest, KUBECTL_VALUES)
        }
        "lxc" | "multipass" => after_name(after_verb(arguments, "exec")?, &[]),
        "apptainer" | "singularity" => {
            const VALUES: Words = &["-B", "-H", "-W", "--bind", "--env", "--home", "--pwd"];
            let rest = after_verb(without(&[]), "exec")?;
            program(without_options(rest, VALUES).get(1..)?)
        }
        "chroot" | "gosu" | "su-exec" => program(without(&[]).get(1..)?),
        "nsenter" => program(without(&["-G", "-S", "-t", "--target"])),
        "ssh" => {
            // Options can stand behind the name of the machine too.
            let words = without(SSH_VALUES).get(1..)?;
            script(without_options(words, SSH_VALUES))
        }
        "runuser"
            if arguments
                .iter()
                .any(|word| word == "-u" || word == "--user") =>
        {
            program(without(&["-g", "-u", "--group", "--user"]))
        }
        "su" | "runuser" => option(arguments, &["--command", "--session-command"], SU_VALUES),
        "sg" => option(arguments, &["--command"], &[]).or_else(|| program(arguments.get(1..)?)),
        "script" => option(arguments, &["--command"], &["-t"])
            .or_else(|| program(without(&["-t"]).get(1..)?)),
        "flock" => {
            const VALUES: Words = &["-E", "-w", "--conflict-exit-code", "--timeout", "--wait"];
            option(arguments, &["--command"], VALUES).or_else(|| program(without(VALUES).get(1..)?))
        }
        "vagrant" => option(after_verb(arguments, "ssh")?, &["--command"], &[]),
        "nix-shell" => {
            let at = arguments
                .iter()
                .position(|w| w == "--run" || w == "--command")?;
            script(arguments.get(at + 1..at + 2)?)
        }
        "watch" => script(without(&["-n", "--interval"])),
        "parallel" => in_parallel(without(PARALLEL_VALUES)),
        "tmux" => in_tmux(arguments),
        "screen" => in_screen(arguments),
        _ => None,
    }
}

/// Whether this starts a new container, which does something whatever runs in it.
pub fn starts_container(name: &str, arguments: &[String]) -> bool {
    CONTAINERS.contains(&name) && container_verb(arguments).is_some_and(|(verb, _)| verb == "run")
}

fn program(words: &[String]) -> Option<Inside<'_>> {
    (!words.is_empty()).then(|| Inside::Program(words.into()))
}

/// Words that the program joins and hands to a shell.
fn script(words: &[String]) -> Option<Inside<'static>> {
    (!words.is_empty()).then(|| Inside::Script(words.join(" ")))
}

fn after_verb<'a>(words: &'a [String], verb: &str) -> Option<&'a [String]> {
    let (first, rest) = words.split_first()?;
    (first == verb).then_some(rest)
}

/// A program behind `--`, or behind the name of the place where it runs.
fn after_name(arguments: &[String], values: Words) -> Option<Inside<'_>> {
    match arguments.iter().position(|word| word == "--") {
        Some(at) => program(&arguments[at + 1..]),
        None => program(without_options(arguments, values).get(1..)?),
    }
}

/// The script in one of these options or in `-c`. One other word can stand before it, such as the
/// name of a user. What follows a second one belongs to another program.
fn option(arguments: &[String], names: Words, values: Words) -> Option<Inside<'static>> {
    let mut words = arguments;
    let mut others = 0;
    while let Some((word, rest)) = words.split_first() {
        words = rest;
        if !is_option(word) {
            others += 1;
            if others > 1 {
                return None;
            }
            continue;
        }
        let behind = behind_c(word, values);
        if let Some(text) = behind.filter(|text| !text.is_empty()) {
            return Some(Inside::Script(text.to_owned()));
        }
        if behind.is_some() || names.contains(&word.as_str()) {
            return script(rest.get(..1)?);
        }
        let value = word
            .split_once('=')
            .filter(|(name, _)| names.contains(name));
        if let Some((_, script)) = value {
            return Some(Inside::Script(script.to_owned()));
        }
        words = &rest[usize::from(takes_next(word, values)).min(rest.len())..];
    }
    None
}

/// What stands directly behind the option `-c` in a word such as `-c`, `-lc` or `-cpytest`. The
/// letters before it are options without a value.
fn behind_c(word: &str, values: Words) -> Option<&str> {
    let (before, behind) = word.strip_prefix('-')?.split_once('c')?;
    let is_flag = |c: char| c.is_ascii_alphabetic() && !values.contains(&&*format!("-{c}"));
    before.chars().all(is_flag).then_some(behind)
}

/// `exec` or `run`, and what follows it.
fn container_verb(arguments: &[String]) -> Option<(&str, &[String])> {
    let mut words = without_options(arguments, CONTAINER_VALUES);
    if let Some(("compose" | "container", rest)) = first_of(words) {
        words = without_options(rest, CONTAINER_VALUES);
    }
    first_of(words).filter(|(verb, _)| matches!(*verb, "exec" | "run"))
}

fn in_container(arguments: &[String]) -> Option<Inside<'_>> {
    let (verb, rest) = container_verb(arguments)?;
    let place = without_options(rest, CONTAINER_VALUES);
    let command = place.get(1..)?;
    let options = &rest[..rest.len() - place.len()];
    let entry = options.iter().enumerate().find_map(|(at, word)| {
        let value = word.strip_prefix("--entrypoint")?;
        let next = options.get(at + 1).map(String::as_str);
        value
            .strip_prefix('=')
            .or(next)
            .filter(|entry| !entry.is_empty())
    });
    if let Some(entry) = entry {
        let words = std::iter::once(entry.to_owned()).chain(command.iter().cloned());
        return Some(Inside::Program(words.collect()));
    }
    // An option here is for the program that the image starts by itself.
    let is_for_image = verb == "run" && command.first().is_some_and(|word| is_option(word));
    program(command).filter(|_| !is_for_image)
}

fn first_of(words: &[String]) -> Option<(&str, &[String])> {
    let (first, rest) = words.split_first()?;
    Some((first, rest))
}

/// `parallel` puts the values behind `:::` into a command, or runs them if there is none.
fn in_parallel(words: &[String]) -> Option<Inside<'static>> {
    let end = words.iter().position(|word| word.starts_with(":::"));
    let (command, values) = words.split_at(end.unwrap_or(words.len()));
    script(command).or_else(|| {
        let (kind, values) = values.split_first()?;
        (kind == ":::").then(|| Inside::Script(values.join("\n")))
    })
}

/// `tmux` types text into a terminal, or starts a command in a new one. `;` separates its commands.
fn in_tmux(arguments: &[String]) -> Option<Inside<'_>> {
    const VALUES: Words = &[
        "-F", "-L", "-N", "-S", "-T", "-c", "-e", "-f", "-h", "-n", "-p", "-s", "-t", "-w", "-x",
        "-y",
    ];
    let mut started = Vec::new();
    let mut text = String::new();
    for command in arguments.split(|word| word == ";") {
        let Some((verb, rest)) = first_of(without_options(command, VALUES)) else {
            continue;
        };
        let options = match verb {
            // Here `-h` and `-l` are no options with a value.
            "split-window" | "splitw" => &["-F", "-c", "-e", "-l", "-p", "-t"][..],
            _ => VALUES,
        };
        let words = without_options(rest, options);
        match verb {
            "send-keys" | "send" => {
                let is_plain = rest[..rest.len() - words.len()]
                    .iter()
                    .any(|word| word == "-l");
                words.iter().for_each(|key| text += &typed(key, is_plain));
            }
            "new-session" | "new" | "new-window" | "neww" | "split-window" | "splitw"
            | "respawn-pane" | "respawnp" | "respawn-window" | "respawnw" | "run-shell" | "run" => {
                // One word is text for a shell, and several are a program with its arguments.
                match words {
                    [] => continue,
                    [script] => text += script,
                    _ => started.extend(program(words)),
                }
            }
            _ => continue,
        }
        text.push('\n');
    }
    if !text.is_empty() {
        started.push(Inside::Script(text));
    }
    (!started.is_empty()).then_some(Inside::Several(started))
}

/// What `tmux send-keys` types for one word, which can be the name of a key.
fn typed(word: &str, is_plain: bool) -> String {
    match word {
        _ if is_plain => word.to_owned(),
        "Space" => " ".to_owned(),
        // Whatever stood in the line before is sent, dropped or changed.
        _ if super::programs::is_key(word) => "\n".to_owned(),
        _ => word.to_owned(),
    }
}

/// `screen` starts a program in a new terminal, or types text into one with `-X stuff`.
fn in_screen(arguments: &[String]) -> Option<Inside<'_>> {
    if let Some(at) = arguments.iter().position(|word| word == "-X") {
        let [verb, text] = arguments.get(at + 1..at + 3)? else {
            return None;
        };
        if verb != "stuff" {
            return None;
        }
        let ends = ["\\n", "\\r", "\\012", "\\015", "^M"];
        let text = ends
            .iter()
            .fold(text.clone(), |text, end| text.replace(end, "\n"));
        return Some(Inside::Script(text));
    }
    const VALUES: Words = &["-S", "-c", "-dmS", "-e", "-h", "-p", "-s", "-t", "-x", "-r"];
    program(without_options(arguments, VALUES))
}
