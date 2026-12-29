// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

//! Faithful port of `dpkg-depcheck` (devscripts 2.26.x) plus the
//! `Devscripts::Set`, `Devscripts::Packages`, and `Devscripts::PackageDeps`
//! perl modules it depends on.
//!
//! Fidelity notes:
//! - Set operations deduplicate through perl hashes; perl `keys %hash`
//!   order is randomized per process, so all hash-derived lists are emitted
//!   in sorted order (the real tool is not self-consistent either).
//! - `Dpkg::Control` stanza parsing replicates HashCore::parse including
//!   continuation-line capture (one leading whitespace char stripped) and
//!   the leading-whitespace-field subtlety.
//! - `die` exits with `$!` when nonzero else 255; plain `warn` writes the
//!   message verbatim to stderr.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

// Perl module paths used in carp/croak diagnostics.
const PACKAGES_PM: &str = "/usr/share/perl5/Devscripts/Packages.pm";

thread_local! {
    static ARGV0: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static PROGNAME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static CONF_MSG: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn set_argv0(a: &str) {
    ARGV0.with(|c| *c.borrow_mut() = a.to_string());
}
fn argv0_static() -> String {
    ARGV0.with(|a| a.borrow().clone())
}
fn set_progname(p: &str) {
    PROGNAME.with(|c| *c.borrow_mut() = p.to_string());
}
fn prog_static_name() -> String {
    PROGNAME.with(|p| p.borrow().clone())
}
fn conf_msg_static() -> String {
    CONF_MSG.with(|c| c.borrow().clone())
}

fn progname(argv0: &str) -> &str {
    argv0.rsplit('/').next().unwrap_or(argv0)
}

fn perl_basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t)
}

fn perl_dirname(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) | None => "/",
        Some(i) => &t[..i],
    }
}

// ── Devscripts::Set ────────────────────────────────────────────────────

fn set_minus(set1: &[String], set2: &[String]) -> Vec<String> {
    let mut count: HashMap<&str, i64> = HashMap::new();
    for i in set1 {
        *count.entry(i.as_str()).or_default() += 1;
    }
    for i in set2 {
        *count.entry(i.as_str()).or_default() -= 1;
    }
    let mut out: Vec<String> = count
        .iter()
        .filter(|(_, &c)| c > 0)
        .map(|(k, _)| k.to_string())
        .collect();
    out.sort();
    out
}

fn set_inter(set1: &[String], set2: &[String]) -> Vec<String> {
    let mut count: HashMap<&str, i64> = HashMap::new();
    for i in set1 {
        *count.entry(i.as_str()).or_default() += 1;
    }
    for i in set2 {
        *count.entry(i.as_str()).or_default() += 1;
    }
    let mut out: Vec<String> = count
        .iter()
        .filter(|(_, &c)| c == 2)
        .map(|(k, _)| k.to_string())
        .collect();
    out.sort();
    out
}

// ── Options ────────────────────────────────────────────────────────────

#[derive(Default)]
struct Opts {
    pkgs: Option<String>,
    allpkgs: bool,
    c_locale: Option<bool>,
    list_files: Option<bool>,
    output: Option<String>,
    strace_output: Option<String>,
    strace_input: Option<String>,
    noconf: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum OptId {
    Help,
    Version,
    All,
    BuildDepends,
    IgnoreDevDeps,
    MinDeps,
    CLocale,
    NoCLocale,
    NoCdotLocale,
    ListFiles,
    NoListFiles,
    NoListdotFiles,
    Output,
    StraceOutput,
    StraceInput,
    Features,
    NoConf,
    Noconf,
}

#[derive(Clone)]
struct Spec {
    id: OptId,
    names: &'static [&'static str],
    short: Option<char>,
    takes_arg: bool,
}

fn specs() -> Vec<Spec> {
    vec![
        Spec {
            id: OptId::Help,
            names: &["help"],
            short: Some('h'),
            takes_arg: false,
        },
        Spec {
            id: OptId::Version,
            names: &["version"],
            short: Some('v'),
            takes_arg: false,
        },
        Spec {
            id: OptId::All,
            names: &["all"],
            short: Some('a'),
            takes_arg: false,
        },
        Spec {
            id: OptId::BuildDepends,
            names: &["build-depends"],
            short: Some('b'),
            takes_arg: false,
        },
        Spec {
            id: OptId::IgnoreDevDeps,
            names: &["ignore-dev-deps"],
            short: Some('d'),
            takes_arg: false,
        },
        Spec {
            id: OptId::MinDeps,
            names: &["min-deps"],
            short: Some('m'),
            takes_arg: false,
        },
        Spec {
            id: OptId::CLocale,
            names: &["c-locale"],
            short: Some('C'),
            takes_arg: false,
        },
        Spec {
            id: OptId::NoCLocale,
            names: &["no-c-locale"],
            short: None,
            takes_arg: false,
        },
        Spec {
            id: OptId::NoCdotLocale,
            names: &["noc-locale"],
            short: None,
            takes_arg: false,
        },
        Spec {
            id: OptId::ListFiles,
            names: &["list-files"],
            short: Some('l'),
            takes_arg: false,
        },
        Spec {
            id: OptId::NoListFiles,
            names: &["no-list-files"],
            short: None,
            takes_arg: false,
        },
        Spec {
            id: OptId::NoListdotFiles,
            names: &["nolist-files"],
            short: None,
            takes_arg: false,
        },
        Spec {
            id: OptId::Output,
            names: &["output"],
            short: Some('o'),
            takes_arg: true,
        },
        Spec {
            id: OptId::StraceOutput,
            names: &["strace-output"],
            short: Some('O'),
            takes_arg: true,
        },
        Spec {
            id: OptId::StraceInput,
            names: &["strace-input"],
            short: Some('I'),
            takes_arg: true,
        },
        Spec {
            id: OptId::Features,
            names: &["features"],
            short: Some('f'),
            takes_arg: true,
        },
        Spec {
            id: OptId::NoConf,
            names: &["no-conf"],
            short: None,
            takes_arg: false,
        },
        Spec {
            id: OptId::Noconf,
            names: &["noconf"],
            short: None,
            takes_arg: false,
        },
    ]
}

/// die() inside a Getopt::Long callback is eval'd by GetOptions; the
/// failure makes GetOptions return false, so the script runs
/// `usage; exit 1`.  The die text itself goes to stderr verbatim.
fn die_feature(msg: &str) -> ! {
    eprint!("{}", msg);
    print!("{}", usage_text(&prog_static_name()));
    std::process::exit(1);
}

fn apply_flag(id: OptId, opts: &mut Opts) -> bool {
    match id {
        OptId::Help => {
            print!("{}", usage_text(&prog_static_name()));
            std::process::exit(0);
        }
        OptId::Version => {
            print!("{}", version_text());
            std::process::exit(0);
        }
        OptId::All => {
            opts.allpkgs = true;
            false
        }
        OptId::BuildDepends => {
            opts.pkgs = Some("build".into());
            false
        }
        OptId::IgnoreDevDeps => {
            opts.pkgs = Some("dev".into());
            false
        }
        OptId::MinDeps => {
            opts.pkgs = Some("min".into());
            false
        }
        OptId::CLocale => {
            opts.c_locale = Some(true);
            false
        }
        OptId::NoCLocale | OptId::NoCdotLocale => {
            opts.c_locale = Some(false);
            false
        }
        OptId::ListFiles => {
            opts.list_files = Some(true);
            false
        }
        OptId::NoListFiles | OptId::NoListdotFiles => {
            opts.list_files = Some(false);
            false
        }
        OptId::NoConf | OptId::Noconf => {
            opts.noconf = true;
            false
        }
        _ => false,
    }
}

fn apply_value(id: OptId, val: &str, opts: &mut Opts, feature: &mut HashMap<String, bool>) {
    match id {
        OptId::Output => opts.output = Some(val.to_string()),
        OptId::StraceOutput => opts.strace_output = Some(val.to_string()),
        OptId::StraceInput => opts.strace_input = Some(val.to_string()),
        OptId::Features => {
            for item in val.split(',') {
                let mut state = true;
                let mut name = item;
                if let Some(rest) = name.strip_prefix('-') {
                    state = false;
                    name = rest;
                } else if let Some(rest) = name.strip_prefix('+') {
                    name = rest;
                }
                match name {
                    "warn-local"
                    | "discard-check-version"
                    | "trace-local"
                    | "catch-alternatives"
                    | "discard-sgml-catalogs" => {
                        feature.insert(name.to_string(), state);
                    }
                    _ => die_feature(&format!("Unknown feature {}\n", name)),
                }
            }
        }
        _ => {}
    }
}

fn getopt_error(msg: &str, prog: &str) -> ! {
    eprintln!("{}", msg);
    print!("{}", usage_text(prog));
    std::process::exit(1);
}

/// Getopt::Long bundling+require_order+auto_abbrev+ignorecase model.
/// Returns remaining @ARGV; help/version exit 0 inside.
fn parse_getopt(
    args: &[String],
    argv0: &str,
    opts: &mut Opts,
    feature: &mut HashMap<String, bool>,
) -> Vec<String> {
    let prog = progname(argv0).to_string();
    let specs = specs();
    let n = args.len();
    let mut i = 0usize;
    // POSIXLY_CORRECT disables auto_abbrev and getopt_compat (+ prefix);
    // bundling/require_order are set explicitly by Configure() afterwards.
    let posix = env::var_os("POSIXLY_CORRECT").is_some();

    while i < n {
        let arg = args[i].clone();
        if arg == "--" {
            i += 1;
            break;
        }
        let is_long = arg.starts_with("--") && arg.len() > 2;
        let is_plus = !posix && arg.starts_with('+') && arg.len() > 1;
        if is_long || is_plus {
            let body = if is_long { &arg[2..] } else { &arg[1..] };
            // '=' split only for '--' starter (longprefix); '+' never splits
            // because bundling==1 disables the getopt_compat '=' path.
            let (name_raw, inline_val) = if is_long {
                match body.find('=') {
                    Some(p) if p > 0 => (&body[..p], Some(body[p + 1..].to_string())),
                    _ => (body, None),
                }
            } else {
                (body, None)
            };
            let lname = name_raw.to_lowercase();
            let mut matched: Vec<(&Spec, String)> = Vec::new();
            for s in &specs {
                let mut hit_name: Option<String> = None;
                for nm in s.names {
                    let lnm = nm.to_lowercase();
                    let matched_name = if posix {
                        lnm == lname
                    } else {
                        lnm.starts_with(&lname)
                    };
                    if matched_name {
                        hit_name = Some(lnm);
                        break;
                    }
                }
                if let Some(hn) = hit_name {
                    matched.push((s, hn));
                }
            }
            if matched.is_empty() {
                getopt_error(&format!("Unknown option: {}", lname), &prog);
            }
            // ambiguity: distinct options (ids) among hits
            let mut ids: Vec<OptId> = Vec::new();
            let mut names: Vec<String> = Vec::new();
            for (s, hn) in &matched {
                if !ids.contains(&s.id) {
                    ids.push(s.id);
                }
                if !names.contains(hn) {
                    names.push(hn.clone());
                }
            }
            if ids.len() > 1 {
                names.sort();
                getopt_error(
                    &format!("Option {} is ambiguous ({})", lname, names.join(", ")),
                    &prog,
                );
            }
            let (spec, display) = matched[0].clone();
            let id = spec.id;
            if spec.takes_arg {
                let val = match inline_val {
                    Some(v) => {
                        if v.is_empty() {
                            getopt_error(
                                &format!("Option {} requires an argument", display),
                                &prog,
                            );
                        }
                        v
                    }
                    None => {
                        i += 1;
                        if i >= n {
                            getopt_error(
                                &format!("Option {} requires an argument", display),
                                &prog,
                            );
                        }
                        args[i].clone()
                    }
                };
                apply_value(id, &val, opts, feature);
            } else {
                if inline_val.is_some() {
                    getopt_error(
                        &format!("Option {} does not take an argument", display),
                        &prog,
                    );
                }
                if apply_flag(id, opts) {
                    return Vec::new();
                }
            }
            i += 1;
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            let chars: Vec<char> = arg[1..].chars().collect();
            let mut j = 0usize;
            while j < chars.len() {
                let c = chars[j];
                let Some(spec) = specs.iter().find(|s| s.short == Some(c)) else {
                    getopt_error(&format!("Unknown option: {}", c), &prog);
                };
                let id = spec.id;
                if spec.takes_arg {
                    let rest: String = chars[j + 1..].iter().collect();
                    let val = if !rest.is_empty() {
                        rest
                    } else {
                        i += 1;
                        if i >= n {
                            // bundled short opt reports its single char
                            getopt_error(&format!("Option {} requires an argument", c), &prog);
                        }
                        args[i].clone()
                    };
                    apply_value(id, &val, opts, feature);
                    j = chars.len();
                } else {
                    if apply_flag(id, opts) {
                        return Vec::new();
                    }
                    j += 1;
                }
            }
            i += 1;
            continue;
        }
        break; // require_order
    }
    args[i..].to_vec()
}

// ── usage / version ────────────────────────────────────────────────────

fn usage_text(prog: &str) -> String {
    let ed = ["disabled", "enabled"];
    format!(
        "Usage:\n  {prog} [options] <command>\nRun <command> and then output packages used to do this.\nOptions:\n  Which packages to report:\n    -a, --all              Report all packages used to run <command>\n    -b, --build-depends    Do not report build-essential or essential packages\n                           used or any of their (direct or indirect)\n                           dependencies\n    -d, --ignore-dev-deps  Do not show packages used which are direct\n                           dependencies of -dev packages used\n    -m, --min-deps         Output a minimal set of packages needed, taking\n                           into account direct dependencies\n    -m implies -d and both imply -b; -a gives additional dependency information\n    if used in conjunction with -b, -d or -m\n\n  -C, --C-locale           Run command with C locale\n  --no-C-locale            Don't change locale\n  -l, --list-files         Report list of files used in each package\n  --no-list-files          Do not report list of files used in each package\n  -o, --output=FILE        Output diagnostic to FILE instead of stdout\n  -O, --strace-output=FILE Write strace output to FILE when tracing <command>\n                           instead of a temporary file\n  -I, --strace-input=FILE  Get strace output from FILE instead of tracing\n                           <command>; strace must be run with -f -q for this\n                           to work\n\n  -f, --features=LIST      Enable or disabled features given in\n                           comma-separated LIST as follows:\n    +feature or feature      enable feature\n    -feature                 disable feature\n\n    Known features and default setting:\n      warn-local             ({ed0}) warn if files in /usr/local are used\n      discard-check-version  ({ed1}) discard execve with only\n                             --version argument; this works around some\n                             configure scripts that check for binaries they\n                             don't use\n      trace-local            (disabled) also try to identify file\n                             accesses in /usr/local\n      catch-alternatives     ({ed0}) catch access to alternatives\n      discard-sgml-catalogs  ({ed0}) discard access to SGML\n                             catalogs; some SGML tools read all the\n                             registered catalogs at startup.\n\n  --no-conf, --noconf        Don't read devscripts config files;\n                             must be the first option given\n  -h, --help                 Display this help and exit\n  -v, --version              Output version information and exit\n\nDefault settings modified by devscripts configuration files:\n{conf_msg}\n",
        prog = prog,
        ed0 = ed[1],
        ed1 = ed[1],
        conf_msg = conf_msg_static(),
    )
}

fn version_text() -> String {
    // The perl heredoc is single-quoted: $progname stays literal.
    "This is $progname, from the Debian devscripts package, version 2.26.7\n\
     Copyright Bill Allombert <ballombe@debian.org> 2001.\n\
     Modifications copyright 2002, 2003 Julian Gilbey <jdg@debian.org>\n\
     This program comes with ABSOLUTELY NO WARRANTY.\n\
     You are free to redistribute this code under the terms of the\n\
     GNU General Public License, version 2 or later.\n"
        .to_string()
}

// ── Devscripts::Packages ───────────────────────────────────────────────

fn multiarch() -> bool {
    Command::new("dpkg")
        .arg("--assert-multi-arch")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn packages_to_files(pkgs: &[String]) -> Vec<String> {
    if pkgs.is_empty() {
        return Vec::new();
    }
    let out = Command::new("dpkg")
        .arg("-L")
        .args(pkgs)
        .env("LC_ALL", "C")
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            // child croak (line 112, exit $!=ENOENT) then parent croak (107)
            eprintln!(
                "can't exec dpkg -L: {} at {} line 112.",
                errno_string(&e),
                PACKAGES_PM
            );
            eprintln!("dpkg -L failed:  at {} line 107.", PACKAGES_PM);
            std::process::exit(255);
        }
    };
    if !out.status.success() {
        eprintln!("dpkg -L failed:  at {} line 107.", PACKAGES_PM);
        std::process::exit(255);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut files = BTreeSet::new();
    for line in text.lines() {
        if line.starts_with("package diverts others to: ") {
            continue;
        }
        if Path::new(line).is_dir() {
            continue;
        }
        files.insert(line.to_string());
    }
    files.into_iter().collect()
}

fn files_to_packages(files: &[String]) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    // perl: open(STDERR, '>&STDOUT') merges stderr into the same stream,
    // preserving interleaved order -> `exec ... 2>&1` is equivalent.
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg("exec dpkg -S \"$@\" 2>&1")
        .arg("dpkg")
        .args(files)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("can't exec dpkg -S: {} at {} line 161.", e, PACKAGES_PM);
            std::process::exit(255);
        }
    };
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    // Both pipes must be drained concurrently to avoid deadlock; read them
    // on threads.  Order between streams is already merged by 2>&1, so we
    // only need stdout's content... except sh's own errors could hit
    // stderr.  perl merges into ONE stream; emulate by concatenating is
    // wrong for ordering, but dpkg writes everything to the merged fd.
    // Read stdout fully; stderr only carries sh-level failures.
    let text_out = std::thread::spawn(move || read_to_end(stdout));
    let text_err = std::thread::spawn(move || read_to_end(stderr));
    let text = text_out.join().unwrap_or_default();
    let _err = text_err.join().unwrap_or_default();
    let status = child.wait().unwrap();

    // perl: if (!close DPKG) { if ($? & 0xff || $? >> 8 != 1) carp(...) }
    // $? & 0xff = signal, $? >> 8 = exit status.
    // close fails unless exit==0; inside, warn unless sig==0 && stat==1
    let (sig, stat) = decode_status(&status);
    if sig != 0 || stat > 1 {
        eprintln!(
            "warning: dpkg -S exited with signal {} and status {} at {} line 150.",
            sig, stat, PACKAGES_PM
        );
    }
    let dpkg_out: Vec<String> = text.lines().map(|s| s.to_string()).collect();

    let mut packages: BTreeSet<String> = BTreeSet::new();
    'files: for curfile in files {
        let mut pkgfrom: Option<String> = None;
        for line in &dpkg_out {
            if line.starts_with("local diversion from: ") {
                continue;
            } else if let Some(rest) = line.strip_prefix("local diversion to: ") {
                if rest == curfile {
                    continue 'files;
                }
            } else if let Some((pkg, to)) = match_diversion(line, "from: ") {
                if curfile == &to {
                    pkgfrom = Some(pkg);
                }
            } else if let Some((pkg, to)) = match_diversion(line, "to: ") {
                if curfile == &to {
                    packages.insert(pkg);
                    continue 'files;
                }
            } else if *line == format!("dpkg: {} not found.", curfile)
                || *line == format!("dpkg-query: no path found matching pattern {}.", curfile)
            {
                continue 'files;
            } else if let Some(pkgs_raw) = match_pkgfile_line(line, curfile) {
                // split /,\s+/ — comma followed by whitespace
                let pkgs: Vec<&str> = split_comma_ws(pkgs_raw).collect();
                if pkgs.len() == 1 || !pkgs.iter().any(|p| p.contains(':')) {
                    for p in pkgs {
                        packages.insert(p.to_string());
                    }
                } else {
                    let mut found = false;
                    for p in &pkgs {
                        if pkgfrom.as_deref() == Some(*p) {
                            packages.insert(pkgfrom.clone().unwrap());
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        eprintln!(
                            "Something wicked happened to the output of dpkg -S {} at {} line 213.",
                            curfile, PACKAGES_PM
                        );
                    }
                }
                continue 'files;
            }
        }
    }
    packages.into_iter().collect()
}

fn split_comma_ws(s: &str) -> impl Iterator<Item = &str> {
    // perl split /,\s+/ — split on comma+whitespace; leading empty field
    // kept if string starts with the pattern? split removes trailing empties.
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        if bytes[i] == b',' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                j += 1;
            }
            if j > i + 1 {
                parts.push(&s[start..i]);
                i = j;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    parts.push(&s[start..]);
    // perl split drops trailing empty fields
    while parts.last().map(|p| p.is_empty()).unwrap_or(false) {
        parts.pop();
    }
    parts.into_iter()
}

fn match_diversion(line: &str, marker: &str) -> Option<(String, String)> {
    // ^diversion by (\S+) (from|to): (.+)$
    let rest = line.strip_prefix("diversion by ")?;
    let sp = rest.find(' ')?;
    let pkg = rest[..sp].to_string();
    let r2 = &rest[sp + 1..];
    let r3 = r2.strip_prefix(marker)?;
    Some((pkg, r3.to_string()))
}

/// ^(.*): \Q$file\E$ — greedy head before the last ": file".
fn match_pkgfile_line<'a>(line: &'a str, curfile: &str) -> Option<&'a str> {
    let suffix = format!(": {}", curfile);
    if !line.ends_with(&suffix) {
        return None;
    }
    Some(&line[..line.len() - suffix.len()])
}

fn read_to_end<R: std::io::Read>(mut r: R) -> String {
    let mut s = String::new();
    let _ = r.read_to_string(&mut s);
    s
}

fn decode_status(s: &std::process::ExitStatus) -> (i32, i32) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return (sig, 0);
        }
    }
    (0, s.code().unwrap_or(0))
}

/// PackagesMatch — spawn `dpkg --status`, parse stanzas, match regex.
fn packages_match(pattern: &str) -> Vec<String> {
    let mut cmd = Command::new("dpkg");
    cmd.arg("--status").stdout(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Unable to run \"dpkg --status\": {}", e);
            std::process::exit(e.raw_os_error().unwrap_or(255));
        }
    };
    let stdout = child.stdout.take().unwrap();
    let text = read_to_end(stdout);
    let _status = child.wait().unwrap();

    let re = regex::Regex::new(&format!("(?m:{})", pattern))
        .unwrap_or_else(|_| regex::Regex::new("a^").unwrap());
    let multi = multiarch();
    let mut matches = Vec::new();
    for stanza in parse_status_stanzas(&text) {
        let out = stanza_output(&stanza);
        if re.is_match(&out) {
            let package = stanza.fields.get("Package").cloned().unwrap_or_default();
            let arch = stanza
                .fields
                .get("Architecture")
                .cloned()
                .unwrap_or_default();
            let mut name = package;
            if arch != "all" && multi {
                name = format!("{}:{}", name, arch);
            }
            matches.push(name);
        }
    }
    matches
}

// ── Dpkg::Control stanza model (HashCore::parse semantics) ────────────

#[derive(Default)]
struct Stanza {
    fields: BTreeMap<String, String>,
    order: Vec<String>,
}

impl Stanza {
    fn get(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(|s| s.as_str())
    }
}

/// Parse one stanza (already split on blank lines is fine — this also
/// stops at the first blank line inside the text).
fn parse_stanza(text: &str) -> Option<Stanza> {
    let mut st = Stanza::default();
    let mut cf: Option<String> = None;
    let mut paraborder = true;
    let mut any = false;
    for raw in text.lines() {
        let line = raw.trim_end().to_string();
        if line.is_empty() && paraborder {
            continue;
        }
        let lead = line.chars().next().unwrap_or('\0');
        if lead == '#' {
            continue;
        }
        paraborder = false;

        let (name, value) = split_field(&line);
        let name_ok = name
            .as_deref()
            .map(|n| !n.is_empty() && n.chars().all(|c| !c.is_whitespace()))
            .unwrap_or(false);
        if name_ok {
            let name = name.unwrap();
            let value = value.unwrap_or_default();
            if !st.fields.contains_key(&name) {
                st.order.push(name.clone());
            }
            st.fields.insert(name.clone(), value);
            cf = Some(name);
            any = true;
        } else if line.starts_with(char::is_whitespace) {
            // continuation: m/^\s(\s*\S.*)$/ — capture = rest after first ws
            let rest = &line[line.chars().next().unwrap().len_utf8()..];
            if rest.chars().any(|c| !c.is_whitespace()) {
                let mut v = rest.to_string();
                if !v.is_empty() && v.chars().all(|c| c == '.') {
                    v = v[1..].to_string();
                }
                if let Some(f) = &cf {
                    let cur = st.fields.get(f).cloned().unwrap_or_default();
                    st.fields.insert(f.clone(), format!("{}\n{}", cur, v));
                }
            }
        } else if line.is_empty() {
            break;
        } else {
            // PGP / unknown format — parse_error in perl; treat as boundary.
            break;
        }
    }
    if any {
        Some(st)
    } else {
        None
    }
}

fn split_field(line: &str) -> (Option<String>, Option<String>) {
    // perl: split /\s*:\s*/, $_, 2 — leftmost ':'; whitespace immediately
    // before the colon is consumed by the match, whitespace after too.
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b':' {
            let mut name_end = i;
            while name_end > 0 && (bytes[name_end - 1] as char).is_whitespace() {
                name_end -= 1;
            }
            let name = line[..name_end].to_string();
            let mut vstart = i + 1;
            while vstart < bytes.len() && (bytes[vstart] as char).is_whitespace() {
                vstart += 1;
            }
            let value = line[vstart..].to_string();
            return (Some(name), Some(value));
        }
    }
    (Some(line.to_string()), None)
}

fn parse_status_stanzas(text: &str) -> Vec<Stanza> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if let Some(st) = parse_stanza(&cur) {
                out.push(st);
            }
            cur.clear();
        } else {
            cur.push_str(line);
            cur.push('\n');
        }
    }
    if let Some(st) = parse_stanza(&cur) {
        out.push(st);
    }
    out
}

/// "$ctrl" stringification: canonical out_order names are lowercase and
/// never match stored capitalized keys, so perl falls back to
/// `$a cmp $b` — alphabetical order — with "Key: value\n cont\n" shape.
fn stanza_output(st: &Stanza) -> String {
    let mut s = String::new();
    for k in &st.order {
        let v = &st.fields[k];
        let mut parts = v.split('\n');
        let first = parts.next().unwrap_or("");
        s.push_str(k);
        s.push(':');
        if !first.is_empty() {
            s.push(' ');
            s.push_str(first);
        }
        s.push('\n');
        for l in parts {
            let l = l.trim_end();
            if l.is_empty() || l.chars().all(|c| c == '.') {
                s.push_str(" .");
                s.push_str(l);
                s.push('\n');
            } else {
                s.push(' ');
                s.push_str(l);
                s.push('\n');
            }
        }
    }
    s
}

// ── Devscripts::PackageDeps ────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Dep {
    One(String),
    Alts(Vec<String>),
}

struct PackageDeps {
    deps: HashMap<String, Vec<Dep>>,
}

impl PackageDeps {
    fn from_status() -> PackageDeps {
        let mut cmd = Command::new("dpkg");
        cmd.arg("--status").stdout(Stdio::piped());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Unable to run 'dpkg --status': {}", e);
                std::process::exit(e.raw_os_error().unwrap_or(255));
            }
        };
        let stdout = child.stdout.take().unwrap();
        let text = read_to_end(stdout);
        let _ = child.wait();
        let mut pd = PackageDeps {
            deps: HashMap::new(),
        };
        pd.parse(&text);
        pd
    }

    fn parse(&mut self, text: &str) {
        let multi = multiarch();
        for stanza in parse_status_stanzas(text) {
            // Status: /^\S+\s+\S+\s+(\S+)$/ — needs at least 3 fields; extra
            // fields still match since $ allows trailing? No — $( end) means
            // the third field must reach end modulo whitespace. Perl regex
            // \s+ is greedy; (\S+)$ captures last non-space run... Actually
            // ^\S+\s+\S+\s+(\S+)$ with "a b c d" → captures "d"? No: \S+ for
            // field2 can't contain space; backtracking gives field3="c" then
            // " d" remains → $ fails → backtrack more → no match? (\S+)$ must
            // be last token; middle \S+\s+ could absorb... "a b c d": try
            // f1=a,f2=b,f3=c→" d" left fails; f2 can't be "b c". So NO match
            // for 4+ fields. Replicate: exactly 3 whitespace-separated fields.
            if let Some(status) = stanza.get("Status") {
                let fields: Vec<&str> = status.split_whitespace().collect();
                if fields.len() == 3 {
                    if fields[2] != "installed" && fields[2] != "unpacked" {
                        continue;
                    }
                } else if fields.len() > 3 {
                    // could still match if... no, see above → skip package?
                    // perl: regex fails → the `if` doesn't fire → package
                    // INCLUDED (unless-branch not taken). Wait: the code is
                    // `if ($ctrl->{Status} =~ /.../)` { unless installed →
                    // next }. If regex DOESN'T match → package kept. So >3
                    // fields → kept.
                } else {
                    continue; // <3 fields → regex can't match → kept?? No:
                              // regex requires 3 groups; <3 fields → no match → kept.
                              // Correction: only skip when regex MATCHES and status
                              // isn't installed/unpacked.
                }
                // Re-derive faithfully below.
            }
            // Faithful re-check:
            let mut skip = false;
            if let Some(status) = stanza.get("Status") {
                let fields: Vec<&str> = status.split_whitespace().collect();
                if fields.len() == 3 && fields[2] != "installed" && fields[2] != "unpacked" {
                    skip = true;
                }
            }
            if skip {
                continue;
            }
            let pkg = stanza.get("Package").unwrap_or("").to_string();
            if pkg.is_empty() {
                continue;
            }
            let mut deps: Vec<Dep> = Vec::new();
            for field in ["Depends", "Pre-Depends"] {
                if let Some(value) = stanza.get(field) {
                    let no_ver = strip_parens(value);
                    let squashed: String =
                        no_ver.chars().filter(|c| *c != ' ' && *c != '\t').collect();
                    for dep_pkg in perl_split(&squashed, ',') {
                        // split /\|/ on "" yields () -> empty arrayref alt
                        let alts: Vec<String> = if dep_pkg.is_empty() {
                            Vec::new()
                        } else {
                            perl_split(dep_pkg, '|')
                                .into_iter()
                                .map(|s| s.to_string())
                                .collect()
                        };
                        if alts.len() == 1 {
                            deps.push(Dep::One(alts.into_iter().next().unwrap()));
                        } else {
                            deps.push(Dep::Alts(alts));
                        }
                    }
                }
            }
            self.deps.insert(pkg.clone(), deps.clone());
            if let Some(arch) = stanza.get("Architecture") {
                if arch != "all" && multi {
                    let arch_deps: Vec<Dep> = deps
                        .iter()
                        .map(|d| match d {
                            Dep::One(s) => Dep::One(format!("{}:{}", s, arch)),
                            Dep::Alts(v) => {
                                Dep::Alts(v.iter().map(|s| format!("{}:{}", s, arch)).collect())
                            }
                        })
                        .collect();
                    self.deps.insert(format!("{}:{}", pkg, arch), arch_deps);
                }
            }
        }
    }

    fn dependencies(&self, pkg: &str) -> Option<&Vec<Dep>> {
        self.deps.get(pkg)
    }

    fn full_dependencies(&self, tops: &[String]) -> Vec<String> {
        if tops.is_empty() {
            return Vec::new();
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack: Vec<String> = tops.to_vec();
        while let Some(next) = if stack.is_empty() {
            None
        } else {
            Some(stack.remove(0))
        } {
            if seen.contains(&next) {
                continue;
            }
            let Some(dlist) = self.deps.get(&next) else {
                continue;
            };
            seen.insert(next);
            for d in dlist {
                match d {
                    Dep::One(s) => stack.push(s.clone()),
                    Dep::Alts(v) => {
                        if let Some(first) = v.first() {
                            stack.push(first.clone());
                        }
                    }
                }
            }
        }
        seen.into_iter().collect()
    }

    fn min_dependencies(&self, pkgs: &[String]) -> (Vec<String>, HashMap<String, String>) {
        let mut min_pkgs: Vec<String> = Vec::new();
        let mut dep_pkgs: HashMap<String, String> = HashMap::new();
        if pkgs.is_empty() {
            return (min_pkgs, dep_pkgs);
        }

        let mut forward: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut reverse: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for p in pkgs {
            forward.insert(p.clone(), BTreeSet::new());
            reverse.insert(p.clone(), BTreeSet::new());
        }
        for p in pkgs {
            let Some(dlist) = self.deps.get(p) else {
                continue;
            };
            // perl: alternatives are unshifted as individual candidates —
            // EVERY alternative becomes an edge (not just the first).
            let mut flat: Vec<String> = Vec::new();
            for d in dlist {
                match d {
                    Dep::One(s) => flat.push(s.clone()),
                    Dep::Alts(v) => flat.extend(v.iter().cloned()),
                }
            }
            for dep in flat {
                if forward.contains_key(&dep) {
                    forward.get_mut(p).unwrap().insert(dep.clone());
                    reverse.get_mut(&dep).unwrap().insert(p.clone());
                }
            }
        }

        'outer: while !forward.is_empty() {
            let keys: Vec<String> = forward.keys().cloned().collect();
            for pkg in keys {
                if forward[&pkg].is_empty() {
                    if !reverse[&pkg].is_empty() {
                        for dep_pkg in reverse[&pkg].iter() {
                            dep_pkgs
                                .entry(pkg.clone())
                                .or_insert_with(|| dep_pkg.clone());
                            forward.get_mut(dep_pkg).unwrap().remove(&pkg);
                        }
                    } else {
                        min_pkgs.push(pkg.clone());
                    }
                    forward.remove(&pkg);
                    reverse.remove(&pkg);
                    continue 'outer;
                }
            }
            let keys: Vec<String> = forward.keys().cloned().collect();
            for pkg in keys {
                if reverse[&pkg].is_empty() {
                    continue;
                }
                let deps: Vec<String> = forward[&pkg].iter().cloned().collect();
                for dep in &deps {
                    if let Some(r) = reverse.get_mut(dep) {
                        r.remove(&pkg);
                    }
                }
                let rdeps: Vec<String> = reverse[&pkg].iter().cloned().collect();
                for dep_pkg in &rdeps {
                    dep_pkgs
                        .entry(pkg.clone())
                        .or_insert_with(|| dep_pkg.clone());
                    if let Some(f) = forward.get_mut(dep_pkg) {
                        f.remove(&pkg);
                    }
                }
                forward.remove(&pkg);
                reverse.remove(&pkg);
                continue 'outer;
            }
            break;
        }
        (min_pkgs, dep_pkgs)
    }
}

fn strip_parens(s: &str) -> String {
    // s/\([^)]+\)//g — remove (...) groups; [^)]+ requires >=1 char and
    // no ')' inside; an unmatched '(' is left alone.
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '(' {
            // find ')' with no ')' before it and at least one char inside
            let mut j = i + 1;
            let mut ok = false;
            while j < bytes.len() {
                if bytes[j] == ')' {
                    ok = j > i + 1;
                    break;
                }
                j += 1;
            }
            if ok {
                i = j + 1;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// perl split /X/ semantics: trailing empty fields dropped, leading kept.
fn perl_split(s: &str, sep: char) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split(sep).collect();
    while parts.last().map(|p| p.is_empty()).unwrap_or(false) {
        parts.pop();
    }
    parts
}

// ── Symlink walking ────────────────────────────────────────────────────

fn is_symlink(p: &str) -> bool {
    fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn abs_path(p: &str, pwd: &str) -> String {
    // Cwd::abs_path resolves all symlinks (realpath semantics).  The file
    // was -f checked already, so canonicalize should succeed; fall back to
    // a lexical absolute path on failure.
    let raw = if p.starts_with('/') {
        p.to_string()
    } else {
        format!("{}/{}", pwd.trim_end_matches('/'), p)
    };
    if let Ok(c) = fs::canonicalize(&raw) {
        return c.to_string_lossy().to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in raw.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    format!("/{}", parts.join("/"))
}

fn next_symlink(file: &str) -> Option<String> {
    let mut filestart = file.to_string();
    let mut fileend = String::new();
    while filestart != "/" {
        if is_symlink(&filestart) {
            let link = fs::read_link(&filestart).ok()?;
            let link = link.to_string_lossy().to_string();
            if link.starts_with('/') {
                return Some(format!("{}{}", link, fileend));
            }
            let mut l = link;
            while let Some(r) = l.strip_prefix("./") {
                l = r.to_string();
            }
            let mut parent = perl_dirname(&filestart).to_string();
            while let Some(r) = l.strip_prefix("../") {
                l = r.to_string();
                parent = perl_dirname(&parent).to_string();
            }
            return Some(format!("{}/{}{}", parent, l, fileend));
        } else {
            fileend = format!("/{}{}", perl_basename(&filestart), fileend);
            filestart = perl_dirname(&filestart).to_string();
        }
    }
    None
}

fn list_symlinks(file: &str, pwd: &str) -> Vec<String> {
    let mut f = if file.starts_with('/') {
        file.to_string()
    } else {
        format!("{}/{}", pwd, file)
    };
    let mut out = vec![f.clone()];
    while let Some(next) = next_symlink(&f) {
        out.push(next.clone());
        f = next;
    }
    out
}

// ── getusedfiles / filterfiles ─────────────────────────────────────────

fn getusedfiles(cmdargs: &[String], opts: &Opts, feature: &HashMap<String, bool>) -> Vec<String> {
    let file: String;
    let cleanup;
    if let Some(inp) = &opts.strace_input {
        file = inp.clone();
        cleanup = false;
    } else {
        // $file = $opts{"strace-output"} || `mktemp ...`; chomp; s%^\s -> ./
        let mut f = match &opts.strace_output {
            Some(o) => o.clone(),
            None => {
                let out = Command::new("mktemp")
                    .args(["--tmpdir", "dpkg-depcheck.XXXXXXXXXX"])
                    .output();
                match out {
                    Ok(o) => String::from_utf8_lossy(&o.stdout)
                        .trim_end_matches('\n')
                        .to_string(),
                    Err(_) => String::new(),
                }
            }
        };
        if f.chars().next().map(|c| c.is_whitespace()).unwrap_or(false) {
            f = format!("./{}", f);
        }
        file = f;
        cleanup = opts.strace_output.is_none();
        let mut sc = Command::new("strace");
        sc.arg("-e")
            .arg("trace=open,openat,execve")
            .arg("-f")
            .arg("-q")
            .arg("-o")
            .arg(&file)
            .args(cmdargs);
        if opts.c_locale == Some(true) {
            sc.env("LC_ALL", "C");
        }
        // perl system(@strace_cmd): $? >> 8 == 0 required; a signaled
        // strace yields $?>>8 == 0 too, so it is NOT an error.
        let failed = match sc.status() {
            Ok(s) => s.code().map(|c| c != 0).unwrap_or(false),
            Err(_) => true, // exec failure -> $? = -1 -> $?>>8 != 0
        };
        if failed {
            let cmdline = std::iter::once("strace".to_string())
                .chain([
                    "-e".into(),
                    "trace=open,openat,execve".into(),
                    "-f".into(),
                    "-q".into(),
                    "-o".into(),
                    file.clone(),
                ])
                .chain(cmdargs.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            // die msg ends with \n -> verbatim; $! is stably EPERM(1) here -> exit 1
            eprintln!("Running strace failed (command line:\n{}", cmdline);
            std::process::exit(1);
        }
    }

    let content = match fs::read_to_string(&file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Cannot open {} for reading: {}", file, errno_string(&e));
            std::process::exit(e.raw_os_error().unwrap_or(0));
        }
    };

    let re =
        regex::Regex::new(r#"^\d+\s+(\w+)\((?:[\w\d_]*, )?\"(\/.*?)\",.*\) = (-?\d+)"#).unwrap();
    let mut openfiles: BTreeSet<String> = BTreeSet::new();
    for line in content.lines() {
        let Some(caps) = re.captures(line) else {
            continue;
        };
        let syscall = caps.get(1).unwrap().as_str();
        let filename = caps.get(2).unwrap().as_str().to_string();
        let status: i64 = caps.get(3).unwrap().as_str().parse().unwrap_or(0);
        match syscall {
            "open" | "openat" => {
                if status < 0 {
                    continue;
                }
            }
            "execve" => {
                if status != 0 {
                    continue;
                }
            }
            _ => continue,
        }
        if feature
            .get("discard-check-version")
            .copied()
            .unwrap_or(true)
        {
            let pat = format!(
                "execve\\(\"{}\", \\[\"[^\"]+\", \"--version\"\\], ",
                regex::escape(&filename)
            );
            let vre = regex::Regex::new(&pat).unwrap();
            if vre.is_match(line) {
                continue;
            }
        }
        openfiles.insert(filename);
    }

    if cleanup {
        let _ = fs::remove_file(&file);
    }
    openfiles.into_iter().collect()
}

fn errno_string(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) if s.ends_with(')') => s[..i].to_string(),
        _ => s,
    }
}

fn filterfiles(files: &[String], feature: &HashMap<String, bool>) -> Vec<String> {
    let pwd = env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "/".to_string());
    let mut out_files: BTreeSet<String> = BTreeSet::new();
    let mut local_files: BTreeSet<String> = BTreeSet::new();
    let mut alternatives: BTreeSet<String> = BTreeSet::new();

    let warn_local = feature.get("warn-local").copied().unwrap_or(true);
    let trace_local = feature.get("trace-local").copied().unwrap_or(false);
    let catch_alt = feature.get("catch-alternatives").copied().unwrap_or(true);
    let discard_sgml = feature
        .get("discard-sgml-catalogs")
        .copied()
        .unwrap_or(true);

    let local_re = regex::Regex::new(r"^/(usr|var)/local(/|$)").unwrap();
    let sgml_re = regex::Regex::new(r"^/usr/share/(sgml/.*\.cat|.*/catalog)").unwrap();
    let alt_re = regex::Regex::new(r"^/etc/alternatives/").unwrap();
    let keep_re = regex::Regex::new(r"^/(bin|etc|lib|sbin|usr|var)").unwrap();

    for file in files {
        if !Path::new(file).is_file() {
            continue;
        }
        let file = abs_path(file, &pwd);
        let links = list_symlinks(&file, &pwd);
        let mut prevlink = String::new();
        for l in links {
            if local_re.is_match(&l) {
                if warn_local {
                    local_files.insert(l.clone());
                }
                if !trace_local {
                    prevlink = l;
                    continue;
                }
            } else if discard_sgml && sgml_re.is_match(&l) {
                continue;
            } else if catch_alt && alt_re.is_match(&l) && !prevlink.is_empty() {
                match fs::read_link(&l) {
                    Ok(target) => {
                        alternatives.insert(format!(
                            "{} --> {}",
                            prevlink,
                            target.to_string_lossy()
                        ));
                    }
                    Err(_) => {
                        eprintln!(
                                "Use of uninitialized value in concatenation (.) or string at {} line 443.",
                                argv0_static()
                            );
                        alternatives.insert(format!("{} --> ", prevlink));
                    }
                }
            }
            prevlink = l.clone();
            if !keep_re.is_match(&l) {
                continue;
            }
            out_files.insert(l);
        }
    }

    if !local_files.is_empty() {
        println!("warning: files in /usr/local or /var/local used:");
        for f in &local_files {
            println!("{}", f);
        }
    }
    if !alternatives.is_empty() {
        println!("warning: alternatives used:");
        for f in &alternatives {
            println!("{}", f);
        }
    }
    out_files.into_iter().collect()
}

// ── main flow ──────────────────────────────────────────────────────────

const KNOWN_FILES: &[&str] = &[
    "/etc/ld.so.cache",
    "/etc/dpkg/shlibs.default",
    "/etc/dpkg/dpkg.cfg",
    "/etc/devscripts.conf",
];

fn run(argv: &[String]) -> i32 {
    let argv0 = argv
        .first()
        .cloned()
        .unwrap_or_else(|| "dpkg-depcheck".into());
    set_argv0(&argv0);
    set_progname(progname(&argv0));
    let mut args: Vec<String> = argv.iter().skip(1).cloned().collect();

    let mut feature: HashMap<String, bool> = HashMap::new();
    feature.insert("warn-local".into(), true);
    feature.insert("discard-check-version".into(), true);
    feature.insert("trace-local".into(), false);
    feature.insert("catch-alternatives".into(), true);
    feature.insert("discard-sgml-catalogs".into(), true);

    let modified_conf_msg;

    if !args.is_empty() && (args[0] == "--no-conf" || args[0] == "--noconf") {
        modified_conf_msg = "  (no configuration files read)".to_string();
        args.remove(0);
    } else {
        let shell_cmd = "DPKG_DEPCHECK_OPTIONS=\"\";\n\
                         for file in /etc/devscripts.conf ~/.devscripts; do\n\
                         [ -f $file ] && . $file; done;\n\
                         echo $DPKG_DEPCHECK_OPTIONS;";
        let out = Command::new("/bin/bash").arg("-c").arg(shell_cmd).output();
        let shell_out = match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
            Err(_) => String::new(),
        };
        let value = shell_out.trim_end_matches('\n').to_string();
        if value.is_empty() {
            modified_conf_msg = "  (none)".to_string();
        } else {
            modified_conf_msg = format!("  DPKG_DEPCHECK_OPTIONS={}", value);
        }
        if !value.is_empty() {
            let mut newargs: Vec<String> =
                value.split_whitespace().map(|s| s.to_string()).collect();
            newargs.extend(args.iter().cloned());
            args = newargs;
        }
    }
    CONF_MSG.with(|c| *c.borrow_mut() = modified_conf_msg);

    let mut opts = Opts {
        pkgs: Some("all".into()),
        ..Default::default()
    };
    let rest = parse_getopt(&args, &argv0, &mut opts, &mut feature);

    if opts.noconf {
        eprintln!(
            "{}: --no-conf is only acceptable as the first command-line option!",
            progname(&argv0)
        );
        return 255;
    }

    let pkgs_mode = opts.pkgs.clone().unwrap_or_else(|| "all".into());
    if pkgs_mode == "all" {
        opts.allpkgs = false;
    } else {
        let ok = Command::new("dpkg")
            .arg("-L")
            .arg("build-essential")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.code() == Some(0))
            .unwrap_or(false);
        if !ok {
            eprintln!(
                "You must have the build-essential package installed or use the --all option"
            );
            return 255;
        }
    }

    if rest.is_empty() && opts.strace_input.is_none() {
        eprintln!(
            "You need to specify a command!  Run {} --help for more info",
            progname(&argv0)
        );
        return 255;
    }

    let usedfiles = getusedfiles(&rest, &opts, &feature);

    let mut outbuf = String::new();
    let mut out_file: Option<fs::File> = None;
    if let Some(o) = &opts.output {
        let mut o = o.clone();
        if o.chars().next().map(|c| c.is_whitespace()).unwrap_or(false) {
            o = format!("./{}", o);
        }
        match fs::File::create(&o) {
            Ok(f) => out_file = Some(f),
            Err(e) => {
                eprintln!(
                    "Cannot open {} for writing: {}\nTrying to use stdout instead",
                    o,
                    errno_string(&e)
                );
            }
        }
    } else {
        outbuf.push_str("\n\n");
        outbuf.push_str(&"-".repeat(70));
        outbuf.push('\n');
    }

    let mut usedfiles = filterfiles(&usedfiles, &feature);

    let known: BTreeSet<&str> = KNOWN_FILES.iter().copied().collect();
    usedfiles.retain(|f| !known.contains(f.as_str()));
    let number_files_used = usedfiles.len();

    let mut packagedeps: Option<PackageDeps> = None;
    let mut used_ess_files: Vec<String> = Vec::new();

    if pkgs_mode != "all" {
        let pd = PackageDeps::from_status();
        let essential = packages_match("^Essential: yes$");
        let mut tops = vec!["build-essential".to_string()];
        tops.extend(essential.iter().cloned());
        let ess_pkgs = pd.full_dependencies(&tops);
        let ess_files = packages_to_files(&ess_pkgs);
        used_ess_files = set_inter(&usedfiles, &ess_files);
        usedfiles = set_minus(&usedfiles, &used_ess_files);
        packagedeps = Some(pd);
    }

    let ess_packages = files_to_packages(&used_ess_files);
    let mut packages = files_to_packages(&usedfiles);
    let mut dep_packages: HashMap<String, String> = HashMap::new();

    if opts.list_files == Some(true) {
        if opts.allpkgs {
            outbuf.push_str(
                "Files used in each of the needed build-essential or essential packages:\n",
            );
            for pkg in &ess_packages {
                let pkgfiles = packages_to_files(std::slice::from_ref(pkg));
                let inter = set_inter(&used_ess_files, &pkgfiles);
                outbuf.push_str(&format!(
                    "Files used in (build-)essential package {}:\n  {}\n",
                    pkg,
                    inter.join("\n  ")
                ));
            }
            outbuf.push('\n');
        }
        outbuf.push_str("Files used in each of the needed packages:\n");
        for pkg in packages.clone() {
            let pkgfiles = packages_to_files(std::slice::from_ref(&pkg));
            let inter = set_inter(&usedfiles, &pkgfiles);
            outbuf.push_str(&format!(
                "Files used in package {}:\n  {}\n",
                pkg,
                inter.join("\n  ")
            ));
            usedfiles = set_minus(&usedfiles, &pkgfiles);
        }
        outbuf.push('\n');
    } else {
        let pkgfiles = packages_to_files(&packages);
        usedfiles = set_minus(&usedfiles, &pkgfiles);
    }

    if pkgs_mode == "dev" {
        let pd = packagedeps.as_ref().unwrap();
        let mut pkgs: BTreeMap<String, ()> = BTreeMap::new();
        for p in &packages {
            pkgs.insert(p.clone(), ());
        }
        for pkg in packages.clone() {
            if !pkg.ends_with("-dev") {
                continue;
            }
            let Some(deps) = pd.dependencies(&pkg) else {
                continue;
            };
            for d in deps {
                let depname = match d {
                    Dep::One(s) => s.clone(),
                    Dep::Alts(v) => v.first().cloned().unwrap_or_default(),
                };
                if pkgs.contains_key(&depname) {
                    dep_packages.insert(depname.clone(), pkg.clone());
                    pkgs.remove(&depname);
                }
            }
        }
        packages = pkgs.keys().cloned().collect();
    } else if pkgs_mode == "min" {
        let pd = packagedeps.as_ref().unwrap();
        let (mins, deps_map) = pd.min_dependencies(&packages);
        packages = mins;
        dep_packages = deps_map;
    }

    if opts.list_files == Some(true) {
        outbuf.push_str(&format!(
            "Summary: {} files considered.\n",
            number_files_used
        ));
    }

    usedfiles.retain(|f| !f.starts_with("/var/"));
    if !usedfiles.is_empty() {
        eprintln!("The following files did not appear to belong to any package:");
        eprintln!("{}", usedfiles.join("\n"));
    }

    outbuf.push_str(&format!(
        "Packages {}:\n  {}\n",
        if pkgs_mode == "all" { "used" } else { "needed" },
        packages.join("\n  ")
    ));

    if opts.allpkgs {
        if !ess_packages.is_empty() {
            outbuf.push_str("\n(Build-)Essential packages used:\n  ");
            outbuf.push_str(&ess_packages.join("\n  "));
            outbuf.push('\n');
        } else {
            outbuf.push_str("\nNo (Build-)Essential packages used\n");
        }
        if !dep_packages.is_empty() {
            outbuf.push_str("\nOther packages used with depending packages listed:\n");
            let mut keys: Vec<&String> = dep_packages.keys().collect();
            keys.sort();
            for k in keys {
                outbuf.push_str(&format!("  {}  <=  {}\n", k, dep_packages[k]));
            }
        }
    }

    if let Some(mut f) = out_file {
        let _ = f.write_all(outbuf.as_bytes());
        let _ = f.flush();
    } else {
        print!("{}", outbuf);
    }
    0
}

fn main() -> std::process::ExitCode {
    let argv: Vec<String> = env::args().collect();
    std::process::ExitCode::from(run(&argv) as u8)
}
