#[derive(Clone, Copy)]
pub(crate) enum PortDir {
    In,
    Out,
}

impl PortDir {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::In => "In",
            Self::Out => "Out",
        }
    }
}

pub(crate) struct PortSpec {
    pub(crate) name: String,
    pub(crate) dir: PortDir,
    pub(crate) width: u32,
}

pub(crate) fn parse(text: &str) -> Vec<PortSpec> {
    let Some(module) = text.find("module ") else {
        return Vec::new();
    };
    let Some(open) = text[module..].find('(').map(|offset| module + offset) else {
        return Vec::new();
    };
    let Some(end) = text[open..].find(");").map(|offset| open + offset) else {
        return Vec::new();
    };
    let mut direction = None;
    let mut width = 1;
    let mut ports = Vec::new();
    for segment in text[open + 1..end].split(',') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        if segment.contains("input") || segment.contains("output") {
            direction = Some(if segment.contains("input") {
                PortDir::In
            } else {
                PortDir::Out
            });
            width = 1;
        }
        if let Some(found) = bracket_width(segment) {
            width = found;
        }
        if let (Some(dir), Some(name)) = (direction, trailing_identifier(segment)) {
            ports.push(PortSpec {
                name: name.to_owned(),
                dir,
                width,
            });
        }
    }
    ports
}

fn bracket_width(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    for index in 0..bytes.len() {
        if bytes[index] != b'[' {
            continue;
        }
        let hi_start = index + 1;
        let mut hi_end = hi_start;
        while hi_end < bytes.len() && bytes[hi_end].is_ascii_digit() {
            hi_end += 1;
        }
        if hi_end == hi_start || hi_end >= bytes.len() || bytes[hi_end] != b':' {
            continue;
        }
        let lo_start = hi_end + 1;
        let mut lo_end = lo_start;
        while lo_end < bytes.len() && bytes[lo_end].is_ascii_digit() {
            lo_end += 1;
        }
        if lo_end == lo_start || lo_end >= bytes.len() || bytes[lo_end] != b']' {
            continue;
        }
        let Ok(hi) = text[hi_start..hi_end].parse::<i64>() else {
            continue;
        };
        let Ok(lo) = text[lo_start..lo_end].parse::<i64>() else {
            continue;
        };
        if let Ok(width) = u32::try_from(hi - lo + 1) {
            return Some(width);
        }
    }
    None
}

fn trailing_identifier(text: &str) -> Option<&str> {
    let text = text.trim_end();
    let bytes = text.as_bytes();
    let mut start = bytes.len();
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    let run = &text[start..];
    let offset = run
        .char_indices()
        .find(|&(_, ch)| ch.is_ascii_alphabetic() || ch == '_')
        .map(|(offset, _)| offset)?;
    Some(&run[offset..])
}
