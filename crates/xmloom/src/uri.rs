//! Minimal RFC 3986 reference resolution.

pub struct Parts<'a> {
    pub scheme: Option<&'a str>,
    pub authority: Option<&'a str>,
    pub path: &'a str,
    pub query: Option<&'a str>,
    pub fragment: Option<&'a str>,
}

pub fn split(u: &str) -> Parts<'_> {
    let mut rest = u;
    let mut fragment = None;
    if let Some(i) = rest.find('#') {
        fragment = Some(&rest[i + 1..]);
        rest = &rest[..i];
    }
    let mut query = None;
    if let Some(i) = rest.find('?') {
        query = Some(&rest[i + 1..]);
        rest = &rest[..i];
    }
    let mut scheme = None;
    if let Some(i) = rest.find(':') {
        let s = &rest[..i];
        if !s.is_empty()
            && s.chars().next().unwrap().is_ascii_alphabetic()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        {
            scheme = Some(s);
            rest = &rest[i + 1..];
        }
    }
    let mut authority = None;
    if let Some(r) = rest.strip_prefix("//") {
        let end = r.find('/').unwrap_or(r.len());
        authority = Some(&r[..end]);
        rest = &r[end..];
    }
    Parts {
        scheme,
        authority,
        path: rest,
        query,
        fragment,
    }
}

pub fn is_absolute(u: &str) -> bool {
    split(u).scheme.is_some()
}

fn remove_dot_segments(path: &str) -> String {
    let mut input = path.to_string();
    let mut output: Vec<String> = Vec::new();
    let abs = input.starts_with('/');
    if abs {
        input.remove(0);
    }
    let segs: Vec<&str> = input.split('/').collect();
    let n = segs.len();
    for (i, s) in segs.iter().enumerate() {
        let last = i == n - 1;
        match *s {
            "." => {
                if last {
                    output.push(String::new());
                }
            }
            ".." => {
                output.pop();
                if last {
                    output.push(String::new());
                }
            }
            _ => output.push(s.to_string()),
        }
    }
    let j = output.join("/");
    if abs {
        format!("/{}", j)
    } else {
        j
    }
}

fn merge(base: &Parts, rel_path: &str) -> String {
    if base.authority.is_some() && base.path.is_empty() {
        format!("/{}", rel_path)
    } else {
        match base.path.rfind('/') {
            Some(i) => format!("{}{}", &base.path[..=i], rel_path),
            None => rel_path.to_string(),
        }
    }
}

/// Resolve `rel` against `base`. Returns None if base is not absolute and rel is relative.
pub fn resolve(rel: &str, base: &str) -> Option<String> {
    let r = split(rel);
    if r.scheme.is_some() {
        return Some(recompose(
            r.scheme,
            r.authority,
            &remove_dot_segments(r.path),
            r.query,
            r.fragment,
        ));
    }
    let b = split(base);
    b.scheme?;
    let (auth, path, query);
    if r.authority.is_some() {
        auth = r.authority;
        path = remove_dot_segments(r.path);
        query = r.query;
    } else {
        if r.path.is_empty() {
            path = b.path.to_string();
            query = if r.query.is_some() { r.query } else { b.query };
        } else {
            if r.path.starts_with('/') {
                path = remove_dot_segments(r.path);
            } else {
                path = remove_dot_segments(&merge(&b, r.path));
            }
            query = r.query;
        }
        auth = b.authority;
    }
    Some(recompose(b.scheme, auth, &path, query, r.fragment))
}

fn recompose(
    scheme: Option<&str>,
    auth: Option<&str>,
    path: &str,
    query: Option<&str>,
    frag: Option<&str>,
) -> String {
    let mut s = String::new();
    if let Some(sc) = scheme {
        s.push_str(sc);
        s.push(':');
    }
    if let Some(a) = auth {
        s.push_str("//");
        s.push_str(a);
    }
    s.push_str(path);
    if let Some(q) = query {
        s.push('?');
        s.push_str(q);
    }
    if let Some(f) = frag {
        s.push('#');
        s.push_str(f);
    }
    s
}

/// Convert a file: URI (or plain path) to a filesystem path.
fn windows_fix(p: String) -> String {
    // "/C:/dir/file" -> "C:/dir/file"
    let b = p.as_bytes();
    if cfg!(windows) && b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        return p[1..].to_string();
    }
    p
}

pub fn to_file_path(u: &str) -> Option<std::path::PathBuf> {
    if let Some(rest) = u.strip_prefix("file://") {
        let p = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(std::path::PathBuf::from(windows_fix(percent_decode(p))));
    }
    if let Some(rest) = u.strip_prefix("file:") {
        return Some(std::path::PathBuf::from(windows_fix(percent_decode(rest))));
    }
    if !is_absolute(u) {
        return Some(std::path::PathBuf::from(u));
    }
    None
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn path_to_uri(p: &std::path::Path) -> String {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(p))
            .unwrap_or(p.to_path_buf())
    };
    let s = abs.to_string_lossy().replace('\\', "/");
    let s = if s.starts_with('/') {
        s
    } else {
        format!("/{}", s)
    };
    let mut out = String::from("file://");
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            _ => out.push(c),
        }
    }
    out
}

/// Is this a syntactically valid URI reference (lenient, as XPath anyURI)?
pub fn is_valid_uri_ref(s: &str) -> bool {
    // reject only clearly invalid: unbalanced %, bad scheme start, spaces in odd places are allowed (escaped)
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if i + 2 >= b.len() && !(i + 2 < b.len()) {
                return false;
            }
            if i + 2 >= b.len() || !(b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit()) {
                return false;
            }
        }
        i += 1;
    }
    if s.contains("##") {
        return false;
    }
    if let Some(i) = s.find(':') {
        let sch = &s[..i];
        if sch.is_empty() {
            return false;
        }
        if sch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !sch.chars().next().unwrap().is_ascii_alphabetic()
        {
            return false;
        }
    }
    true
}

pub fn encode_for_uri(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn iri_to_uri(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let cp = c as u32;
        if cp <= 0x20 || cp >= 0x7f || "<>\"{}|\\^`".contains(c) {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{:02X}", b));
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn escape_html_uri(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let cp = c as u32;
        if (32..=126).contains(&cp) {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}
