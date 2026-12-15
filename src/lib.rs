//! pwd — print the full filename of the current working directory.
//!
//! Faithful port of GNU coreutils 9.4 `src/pwd.c`: logical ($PWD)
//! and physical getcwd paths, the robust_getcwd walk-up fallback,
//! and getopt_long("LP") option handling.

use std::os::unix::ffi::OsStrExt;

// ------------------------------------------------------------------
// diagnostics / quoting (same engine as SigmaOS-stty)
// ------------------------------------------------------------------

fn progname() -> Vec<u8> {
    std::env::args_os()
        .next()
        .map(|a| a.as_os_str().as_bytes().to_vec())
        .unwrap_or_else(|| b"runcon".to_vec())
}

fn progname_str() -> String {
    String::from_utf8_lossy(&progname()).into_owned()
}

fn err_str(e: i32) -> String {
    unsafe {
        let p = libc::strerror(e);
        if p.is_null() {
            return format!("Unknown error {e}");
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// error(status, errno, fmt): "{prog}: {msg}" + optional ": {err}".
pub fn error_msg(msg: &str, err: Option<i32>) -> String {
    match err {
        Some(e) if e != 0 => format!("{}: {}: {}", progname_str(), msg, err_str(e)),
        _ => format!("{}: {}", progname_str(), msg),
    }
}

/// quotef: shell_escape (quote only when needed).
pub fn quotef(s: &[u8]) -> String {
    let needs = s.iter().any(|&b| {
        !(b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'_' | b'-' | b'.' | b'/' | b':' | b'@' | b'%' | b'+' | b',' | b'='
            ))
    });
    if !needs && !s.is_empty() {
        return String::from_utf8_lossy(s).into_owned();
    }
    quoteaf(s)
}

// ------------------------------------------------------------------
// quotearg (locale / shell-escape styles) — same engine as siblings
// ------------------------------------------------------------------

fn utf8_locale() -> bool {
    use std::sync::OnceLock;
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        libc::setlocale(libc::LC_ALL, b"\0".as_ptr() as *const libc::c_char);
        let cs = libc::nl_langinfo(libc::CODESET);
        if cs.is_null() {
            return false;
        }
        let s = std::ffi::CStr::from_ptr(cs).to_string_lossy();
        s.eq_ignore_ascii_case("UTF-8") || s.eq_ignore_ascii_case("UTF8")
    })
}

fn utf8_decode(b: &[u8]) -> Option<(char, usize)> {
    let b0 = *b.first()?;
    if b0 < 0x80 {
        return Some((b0 as char, 1));
    }
    let (cp, len) = if b0 & 0xe0 == 0xc0 {
        (b0 as u32 & 0x1f, 2)
    } else if b0 & 0xf0 == 0xe0 {
        (b0 as u32 & 0x0f, 3)
    } else if b0 & 0xf8 == 0xf0 {
        (b0 as u32 & 0x07, 4)
    } else if b0 & 0xfc == 0xf8 {
        (b0 as u32 & 0x03, 5)
    } else if b0 & 0xfe == 0xfc {
        (b0 as u32 & 0x01, 6)
    } else {
        return None;
    };
    if b.len() < len {
        return None;
    }
    let mut cp = cp;
    for &x in &b[1..len] {
        if x & 0xc0 != 0x80 {
            return None;
        }
        cp = (cp << 6) | (x as u32 & 0x3f);
    }
    let min = match len {
        2 => 0x80,
        3 => 0x800,
        4 => 0x10000,
        5 => 0x200000,
        _ => 0x4000000,
    };
    if cp < min || cp > 0x7fffffff || (0xd800..=0xdfff).contains(&cp) {
        return None;
    }
    char::from_u32(cp).map(|c| (c, len))
}

/// locale_quoting_style via quote(): ‘x’ in UTF-8 locales, 'x' otherwise.
pub fn quote(s: &[u8]) -> String {
    let utf8 = utf8_locale();
    let (l, r) = if utf8 {
        ('\u{2018}', '\u{2019}')
    } else {
        ('\'', '\'')
    };
    let mut out = String::new();
    out.push(l);
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        match b {
            0x07 => out.push_str("\\a"),
            0x08 => out.push_str("\\b"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            0x0b => out.push_str("\\v"),
            0x0c => out.push_str("\\f"),
            b'\r' => out.push_str("\\r"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                if utf8 {
                    if let Some((ch, len)) = utf8_decode(&s[i..]) {
                        if len > 1 && !ch.is_control() {
                            out.push(ch);
                            i += len;
                            continue;
                        }
                    }
                }
                out.push_str(&format!("\\{:03o}", b));
            }
        }
        i += 1;
    }
    out.push(r);
    out
}

/// shell_escape_always_quoting_style via quoteaf().
pub fn quoteaf(s: &[u8]) -> String {
    let utf8 = utf8_locale();
    let printable = |b: u8| (0x20..=0x7e).contains(&b);
    let mut needs_ansi = false;
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        if printable(b) && b != b'\'' {
            i += 1;
            continue;
        }
        if utf8 && b >= 0x80 {
            if let Some((ch, len)) = utf8_decode(&s[i..]) {
                if len > 1 && !ch.is_control() {
                    i += len;
                    continue;
                }
            }
        }
        if b == b'\'' {
            i += 1;
            continue;
        }
        needs_ansi = true;
        break;
    }
    if !needs_ansi {
        let has_squote = s.contains(&b'\'');
        let has_dq_special = s
            .iter()
            .any(|&b| matches!(b, b'"' | b'$' | b'`' | b'\\' | b'!'));
        if has_squote && !has_dq_special {
            let mut out = String::from("\"");
            for &b in s {
                match b {
                    b'"' | b'$' | b'`' | b'\\' | b'!' => {
                        out.push('\\');
                        out.push(b as char);
                    }
                    _ => out.push(b as char),
                }
            }
            out.push('"');
            return out;
        }
        let mut out = String::from("'");
        for &b in s {
            if b == b'\'' {
                out.push_str("'\\''");
            } else {
                out.push(b as char);
            }
        }
        out.push('\'');
        return out;
    }
    let ansi_escape = |out: &mut String, b: u8| match b {
        0x07 => out.push_str("\\a"),
        0x08 => out.push_str("\\b"),
        b'\t' => out.push_str("\\t"),
        b'\n' => out.push_str("\\n"),
        0x0b => out.push_str("\\v"),
        0x0c => out.push_str("\\f"),
        b'\r' => out.push_str("\\r"),
        b'\\' => out.push_str("\\\\"),
        b'\'' => out.push_str("\\'"),
        _ => out.push_str(&format!("\\{:03o}", b)),
    };
    let mut out = String::new();
    let mut i = 0usize;
    while i < s.len() {
        let b = s[i];
        let simple = printable(b)
            || b == b'\''
            || (utf8
                && b >= 0x80
                && utf8_decode(&s[i..])
                    .map(|(ch, _)| !ch.is_control())
                    .unwrap_or(false));
        if simple {
            let mut j = i;
            while j < s.len() {
                let b2 = s[j];
                let ok = printable(b2)
                    || b2 == b'\''
                    || (utf8
                        && b2 >= 0x80
                        && utf8_decode(&s[j..])
                            .map(|(ch, len)| !ch.is_control() && len > 1)
                            .unwrap_or(false));
                if !ok {
                    break;
                }
                if b2 >= 0x80 {
                    if let Some((_, l)) = utf8_decode(&s[j..]) {
                        j += l;
                    } else {
                        j += 1;
                    }
                } else {
                    j += 1;
                }
            }
            if i == 0 {
                out.push('\'');
            }
            let start = i;
            i = j;
            out.push('\'');
            out.push_str(&String::from_utf8_lossy(&s[start..i]));
            out.push('\'');
            continue;
        }
        out.push_str("$'");
        ansi_escape(&mut out, b);
        i += 1;
        while i < s.len() {
            let b2 = s[i];
            let is_simple = printable(b2)
                || b2 == b'\''
                || (utf8
                    && b2 >= 0x80
                    && utf8_decode(&s[i..])
                        .map(|(ch, _)| !ch.is_control())
                        .unwrap_or(false));
            if is_simple {
                break;
            }
            ansi_escape(&mut out, b2);
            i += 1;
        }
    }
    out
}

// ------------------------------------------------------------------
// runcon — faithful port of GNU coreutils 9.4 src/runcon.c
// ------------------------------------------------------------------

use std::ffi::CString;

// libselinux FFI (selinux/selinux.h + selinux/context.h)
unsafe extern "C" {
    fn is_selinux_enabled() -> libc::c_int;
    fn getcon(context: *mut *mut libc::c_char) -> libc::c_int;
    fn setexeccon(context: *const libc::c_char) -> libc::c_int;
    fn getfilecon(path: *const libc::c_char, context: *mut *mut libc::c_char) -> libc::c_int;
    fn freecon(con: *mut libc::c_char);
    fn security_check_context(con: *const libc::c_char) -> libc::c_int;
    fn security_compute_create(
        scon: *const libc::c_char,
        tcon: *const libc::c_char,
        tclass: u32,
        newcon: *mut *mut libc::c_char,
    ) -> libc::c_int;
    fn string_to_security_class(class_name: *const libc::c_char) -> u32;
    fn context_new(con: *const libc::c_char) -> *mut libc::c_void;
    fn context_str(con: *mut libc::c_void) -> *const libc::c_char;
    fn context_user_set(con: *mut libc::c_void, user: *const libc::c_char) -> libc::c_int;
    fn context_type_set(con: *mut libc::c_void, type_: *const libc::c_char) -> libc::c_int;
    fn context_range_set(con: *mut libc::c_void, range: *const libc::c_char) -> libc::c_int;
    fn context_role_set(con: *mut libc::c_void, role: *const libc::c_char) -> libc::c_int;
}

const EXIT_CANCELED: i32 = 125;
const EXIT_CANNOT_INVOKE: i32 = 126;
const EXIT_ENOENT: i32 = 127;

fn errno() -> i32 {
    unsafe { *libc::__errno_location() }
}

fn cstr_arg(b: &[u8]) -> CString {
    CString::new(b).unwrap_or_default()
}

#[derive(Debug)]
struct Opts {
    role: Option<Vec<u8>>,
    range: Option<Vec<u8>>,
    user: Option<Vec<u8>>,
    type_: Option<Vec<u8>>,
    compute: bool,
    rest: Vec<Vec<u8>>,
}

impl Opts {
    fn has_modifiers(&self) -> bool {
        self.user.is_some()
            || self.role.is_some()
            || self.type_.is_some()
            || self.range.is_some()
            || self.compute
    }
}

/// (canonical name, short char, takes_arg)
const LONGS: &[(&[u8], u8, bool)] = &[
    (b"role", b'r', true),
    (b"type", b't', true),
    (b"user", b'u', true),
    (b"range", b'l', true),
    (b"compute", b'c', false),
    (b"help", 0, false),
    (b"version", 0, false),
];

fn try_help() -> i32 {
    eprintln!("Try '{} --help' for more information.", progname_str());
    EXIT_CANCELED
}

/// getopt_long("+r:t:u:l:c", long_options): '+' stops option scanning
/// at the first non-option operand.
fn parse_args(args: &[Vec<u8>]) -> Result<Opts, i32> {
    let mut o = Opts {
        role: None,
        range: None,
        user: None,
        type_: None,
        compute: false,
        rest: Vec::new(),
    };
    let set = |slot: &mut Option<Vec<u8>>, val: Vec<u8>, what: &str| -> Result<(), i32> {
        if slot.is_some() {
            eprintln!("{}: multiple {}", progname_str(), what);
            return Err(EXIT_CANCELED);
        }
        *slot = Some(val);
        Ok(())
    };
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if a == b"--" {
            i += 1;
            break;
        }
        if a.len() > 2 && a.starts_with(b"--") {
            let body = &a[2..];
            let (name, eq) = match body.iter().position(|&c| c == b'=') {
                Some(p) => (&body[..p], Some(&body[p + 1..])),
                None => (body, None),
            };
            let mut chosen: Option<&'static (&'static [u8], u8, bool)> = None;
            let mut ambiguous = false;
            for l in LONGS {
                if l.0.starts_with(name) {
                    match chosen {
                        Some(c) if c.0 != l.0 => ambiguous = true,
                        None => chosen = Some(l),
                        _ => {}
                    }
                }
            }
            // exact match wins over prefix ambiguity
            if ambiguous && !LONGS.iter().any(|l| l.0 == name) {
                let mut poss = String::new();
                for l in LONGS.iter().filter(|l| l.0.starts_with(name)) {
                    poss.push_str(&format!(" '--{}'", String::from_utf8_lossy(l.0)));
                }
                eprintln!(
                    "{}: option '{}' is ambiguous; possibilities:{}",
                    progname_str(),
                    String::from_utf8_lossy(a),
                    poss
                );
                return Err(try_help());
            }
            let Some(&(lname, ch, takes_arg)) = chosen else {
                eprintln!(
                    "{}: unrecognized option '--{}'",
                    progname_str(),
                    String::from_utf8_lossy(name)
                );
                return Err(try_help());
            };
            if ch == 0 {
                if eq.is_some() {
                    eprintln!(
                        "{}: option '--{}' doesn't allow an argument",
                        progname_str(),
                        String::from_utf8_lossy(lname)
                    );
                    return Err(try_help());
                }
                if lname == b"help" {
                    print!("{}", help_text());
                } else {
                    print!("{}", version_text());
                }
                return Err(0);
            }
            let val = if takes_arg {
                match eq {
                    Some(v) => v.to_vec(),
                    None => {
                        i += 1;
                        if i >= args.len() {
                            eprintln!(
                                "{}: option '--{}' requires an argument",
                                progname_str(),
                                String::from_utf8_lossy(lname)
                            );
                            return Err(try_help());
                        }
                        args[i].clone()
                    }
                }
            } else {
                if eq.is_some() {
                    eprintln!(
                        "{}: option '--{}' doesn't allow an argument",
                        progname_str(),
                        String::from_utf8_lossy(lname)
                    );
                    return Err(try_help());
                }
                o.compute = true;
                i += 1;
                continue;
            };
            match ch {
                b'r' => set(&mut o.role, val, "roles")?,
                b't' => set(&mut o.type_, val, "types")?,
                b'u' => set(&mut o.user, val, "users")?,
                _ => set(&mut o.range, val, "levelranges")?,
            }
            i += 1;
            continue;
        }
        if a.len() > 1 && a[0] == b'-' {
            let mut j = 1usize;
            while j < a.len() {
                let c = a[j];
                match c {
                    b'c' => {
                        o.compute = true;
                        j += 1;
                    }
                    b'r' | b't' | b'u' | b'l' => {
                        let val = if j + 1 < a.len() {
                            a[j + 1..].to_vec()
                        } else {
                            i += 1;
                            if i >= args.len() {
                                eprintln!(
                                    "{}: option requires an argument -- '{}'",
                                    progname_str(),
                                    (c as char).escape_default()
                                );
                                return Err(try_help());
                            }
                            args[i].clone()
                        };
                        match c {
                            b'r' => set(&mut o.role, val, "roles")?,
                            b't' => set(&mut o.type_, val, "types")?,
                            b'u' => set(&mut o.user, val, "users")?,
                            _ => set(&mut o.range, val, "levelranges")?,
                        }
                        j = a.len();
                    }
                    _ => {
                        eprintln!(
                            "{}: invalid option -- '{}'",
                            progname_str(),
                            (c as char).escape_default()
                        );
                        return Err(try_help());
                    }
                }
            }
            i += 1;
            continue;
        }
        break; // first non-option: '+' ordering stops option scanning
    }
    o.rest = args[i..].to_vec();
    Ok(o)
}

fn get_current_context() -> Result<*mut libc::c_char, i32> {
    let mut cur: *mut libc::c_char = std::ptr::null_mut();
    if unsafe { getcon(&mut cur) } < 0 {
        let e = errno();
        eprintln!("{}", error_msg("failed to get current context", Some(e)));
        return Err(EXIT_CANCELED);
    }
    Ok(cur)
}

fn cstr_to_string(p: *const libc::c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes().to_vec()
}

pub fn run() -> i32 {
    let args: Vec<Vec<u8>> = std::env::args_os()
        .skip(1)
        .map(|a| a.as_os_str().as_bytes().to_vec())
        .collect();
    let o = match parse_args(&args) {
        Ok(o) => o,
        Err(rc) => return rc,
    };

    if o.rest.is_empty() {
        match get_current_context() {
            Ok(cur) => {
                println!("{}", String::from_utf8_lossy(&cstr_to_string(cur)));
                unsafe { freecon(cur) };
                0
            }
            Err(rc) => rc,
        }
    } else {
        run_with_args(&o)
    }
}

fn run_with_args(o: &Opts) -> i32 {
    // context operand exists only when no modifiers were given
    let context_operand: Option<&[u8]> = if !o.has_modifiers() {
        o.rest.first().map(|v| v.as_slice())
    } else {
        None
    };
    let idx = if context_operand.is_some() { 1 } else { 0 };

    // C: if (optind >= argc) → "no command specified" + usage(125)
    // (the inner optind>=argc check in the context branch is dead code:
    //  rest.is_empty() already returned above)
    if idx >= o.rest.len() {
        eprintln!("{}: no command specified", progname_str());
        return try_help();
    }
    let cmd = &o.rest[idx];

    if unsafe { is_selinux_enabled() } != 1 {
        eprintln!(
            "{}",
            error_msg(
                &format!("{} may be used only on a SELinux kernel", progname_str()),
                None
            )
        );
        return EXIT_CANCELED;
    }

    let mut cur_context: *mut libc::c_char = std::ptr::null_mut();
    let con: *mut libc::c_void;

    if let Some(ctx) = context_operand {
        let c = cstr_arg(ctx);
        con = unsafe { context_new(c.as_ptr()) };
        if con.is_null() {
            let e = errno();
            eprintln!(
                "{}",
                error_msg(
                    &format!("failed to create security context: {}", quote(ctx)),
                    Some(e)
                )
            );
            return EXIT_CANCELED;
        }
    } else {
        match get_current_context() {
            Ok(cur) => cur_context = cur,
            Err(rc) => return rc,
        }

        if o.compute {
            let f = cstr_arg(cmd);
            let mut file_context: *mut libc::c_char = std::ptr::null_mut();
            if unsafe { getfilecon(f.as_ptr(), &mut file_context) } == -1 {
                let e = errno();
                eprintln!(
                    "{}",
                    error_msg(
                        &format!("failed to get security context of {}", quoteaf(cmd)),
                        Some(e)
                    )
                );
                return EXIT_CANCELED;
            }
            let cs = unsafe { std::ffi::CStr::from_ptr(cur_context) };
            let fs = unsafe { std::ffi::CStr::from_ptr(file_context) };
            let tclass =
                unsafe { string_to_security_class(b"process\0".as_ptr() as *const libc::c_char) };
            let mut new_context: *mut libc::c_char = std::ptr::null_mut();
            if unsafe {
                security_compute_create(cs.as_ptr(), fs.as_ptr(), tclass, &mut new_context)
            } != 0
            {
                let e = errno();
                eprintln!("{}", error_msg("failed to compute a new context", Some(e)));
                return EXIT_CANCELED;
            }
            unsafe {
                freecon(file_context);
                freecon(cur_context);
            }
            cur_context = new_context;
        }

        let cs = unsafe { std::ffi::CStr::from_ptr(cur_context) };
        con = unsafe { context_new(cs.as_ptr()) };
        if con.is_null() {
            let e = errno();
            eprintln!(
                "{}",
                error_msg(
                    &format!(
                        "failed to create security context: {}",
                        quote(cs.to_bytes())
                    ),
                    Some(e)
                )
            );
            return EXIT_CANCELED;
        }
        // GNU order: user, type, range, role
        macro_rules! set_field {
            ($field:ident, $func:ident, $what:literal) => {
                if let Some(v) = &o.$field {
                    let vc = cstr_arg(v);
                    if unsafe { $func(con, vc.as_ptr()) } != 0 {
                        let e = errno();
                        eprintln!(
                            "{}",
                            error_msg(
                                &format!("failed to set new {}: {}", $what, quote(v)),
                                Some(e)
                            )
                        );
                        return EXIT_CANCELED;
                    }
                }
            };
        }
        set_field!(user, context_user_set, "user");
        set_field!(type_, context_type_set, "type");
        set_field!(range, context_range_set, "range");
        set_field!(role, context_role_set, "role");
    }

    let cs = unsafe { context_str(con) };
    let cs_bytes = cstr_to_string(cs);
    if unsafe { security_check_context(cs) } < 0 {
        let e = errno();
        eprintln!(
            "{}",
            error_msg(&format!("invalid context: {}", quote(&cs_bytes)), Some(e))
        );
        return EXIT_CANCELED;
    }

    if unsafe { setexeccon(cs) } != 0 {
        let e = errno();
        eprintln!(
            "{}",
            error_msg(
                &format!("unable to set security context {}", quote(&cs_bytes)),
                Some(e)
            )
        );
        return EXIT_CANCELED;
    }
    if !cur_context.is_null() {
        unsafe { freecon(cur_context) };
    }

    // (compute_trans ? execv : execvp) (argv[optind], argv + optind)
    let tail = &o.rest[idx..];
    let cargs: Vec<CString> = tail.iter().map(|a| cstr_arg(a)).collect();
    let mut argv: Vec<*const libc::c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
    argv.push(std::ptr::null());
    let cmd_c = cstr_arg(cmd);
    unsafe {
        if o.compute {
            libc::execv(cmd_c.as_ptr(), argv.as_ptr());
        } else {
            libc::execvp(cmd_c.as_ptr(), argv.as_ptr());
        }
    }
    let e = errno();
    let status = if e == libc::ENOENT {
        EXIT_ENOENT
    } else {
        EXIT_CANNOT_INVOKE
    };
    eprintln!("{}", error_msg(&quote(cmd), Some(e)));
    status
}

fn help_text() -> String {
    let p = progname_str();
    let mut s = String::new();
    s.push_str(&format!("Usage: {p} CONTEXT COMMAND [args]\n"));
    s.push_str(&format!(
        "  or:  {p} [ -c ] [-u USER] [-r ROLE] [-t TYPE] [-l RANGE] COMMAND [args]\n"
    ));
    s.push_str("Run a program in a different SELinux security context.\n");
    s.push_str("With neither CONTEXT nor COMMAND, print the current security context.\n\n");
    s.push_str("Mandatory arguments to long options are mandatory for short options too.\n");
    s.push_str("  CONTEXT            Complete security context\n");
    s.push_str("  -c, --compute      compute process transition context before modifying\n");
    s.push_str("  -t, --type=TYPE    type (for same role as parent)\n");
    s.push_str("  -u, --user=USER    user identity\n");
    s.push_str("  -r, --role=ROLE    role\n");
    s.push_str("  -l, --range=RANGE  levelrange\n");
    s.push_str("      --help        display this help and exit\n");
    s.push_str("      --version     output version information and exit\n\n");
    s.push_str("Exit status:\n");
    s.push_str("  125  if the runcon command itself fails\n");
    s.push_str("  126  if COMMAND is found but cannot be invoked\n");
    s.push_str("  127  if COMMAND cannot be found\n");
    s.push_str("  -    the exit status of COMMAND otherwise\n\n");
    s.push_str("GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n");
    s.push_str("Full documentation <https://www.gnu.org/software/coreutils/runcon>\n");
    s.push_str("or available locally via: info '(coreutils) runcon invocation'\n");
    s
}

fn version_text() -> String {
    String::from(
        "runcon (SigmaOS) 0.1.0\n\
Copyright (C) 2026 SigmaOS Contributors.\n\
License GPLv3+: GNU GPL version 3 or later <https://www.gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Russell Coker.\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<Vec<u8>> {
        args.iter().map(|a| a.as_bytes().to_vec()).collect()
    }

    #[test]
    fn parses_context_and_command() {
        let o = parse_args(&v(&["ctx", "cmd", "arg"])).unwrap();
        assert_eq!(o.rest, v(&["ctx", "cmd", "arg"]));
        assert!(!o.has_modifiers());
    }

    #[test]
    fn plus_ordering_stops_at_first_operand() {
        let o = parse_args(&v(&["ctx", "-t", "x"])).unwrap();
        assert_eq!(o.rest, v(&["ctx", "-t", "x"]));
        assert!(o.type_.is_none());
    }

    #[test]
    fn modifiers_set_fields() {
        let o = parse_args(&v(&[
            "-u",
            "u1",
            "-rrole",
            "--type=t2",
            "--range",
            "l1",
            "cmd",
        ]))
        .unwrap();
        assert_eq!(o.user.as_deref(), Some(&b"u1"[..]));
        assert_eq!(o.role.as_deref(), Some(&b"role"[..]));
        assert_eq!(o.type_.as_deref(), Some(&b"t2"[..]));
        assert_eq!(o.range.as_deref(), Some(&b"l1"[..]));
        assert_eq!(o.rest, v(&["cmd"]));
    }

    #[test]
    fn dashdash_terminates_options() {
        let o = parse_args(&v(&["--", "-t", "x"])).unwrap();
        assert_eq!(o.rest, v(&["-t", "x"]));
        assert!(o.type_.is_none());
    }

    #[test]
    fn duplicate_role_is_fatal() {
        assert_eq!(parse_args(&v(&["-r", "a", "-r", "b"])).unwrap_err(), 125);
    }

    #[test]
    fn ambiguous_prefix_is_fatal() {
        assert_eq!(parse_args(&v(&["--r", "x"])).unwrap_err(), 125);
    }

    #[test]
    fn compute_flag_and_prefix() {
        let o = parse_args(&v(&["--co", "cmd"])).unwrap();
        assert!(o.compute);
        assert_eq!(o.rest, v(&["cmd"]));
    }

    #[test]
    fn attached_short_arg() {
        let o = parse_args(&v(&["-rx", "cmd"])).unwrap();
        assert_eq!(o.role.as_deref(), Some(&b"x"[..]));
    }
}
