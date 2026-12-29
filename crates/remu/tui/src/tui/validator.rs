pub(super) fn is_incomplete(line: &str) -> bool {
    let mut depth: isize = 0;
    for c in line.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_unclosed_braces() {
        assert!(is_incomplete("{ step 10"));
        assert!(!is_incomplete("{ step 10 }"));
        assert!(!is_incomplete("step 10"));
        assert!(!is_incomplete("}"));
    }
}
