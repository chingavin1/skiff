//! M6.1 file masks/filters: `include;exclude` specs over case-insensitive
//! `*`/`?` globs, matched against entry NAMES (basenames). Exclusions win
//! over inclusions; an empty spec matches everything. Walks skip masked
//! directories entirely (whole subtrees).

/// Iterative glob match over `*` and `?`, case-insensitive.
/// (Moved from the app crate so masks and remote find share one engine.)
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let n: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut back = 0usize;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            back = ni;
        } else if let Some(s) = star {
            pi = s + 1;
            back += 1;
            ni = back;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Parsed mask spec: `*.log;!.git*` — `;`-separated globs, `!` prefix =
/// exclude. Empty includes = allow-all (excludes still apply).
#[derive(Debug, Clone, Default)]
pub struct MaskSet {
    includes: Vec<String>,
    excludes: Vec<String>,
}

impl MaskSet {
    pub fn parse(spec: &str) -> Self {
        let mut includes = Vec::new();
        let mut excludes = Vec::new();
        for part in spec.split(';') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some(rest) = p.strip_prefix('!') {
                let rest = rest.trim();
                if !rest.is_empty() {
                    excludes.push(rest.to_string());
                }
            } else {
                includes.push(p.to_string());
            }
        }
        Self { includes, excludes }
    }

    pub fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    /// Name-based match: at least one include (or no includes at all) and
    /// no exclude hit.
    pub fn matches(&self, name: &str) -> bool {
        let inc_ok = self.includes.is_empty() || self.includes.iter().any(|p| glob_match(p, name));
        let exc_hit = self.excludes.iter().any(|p| glob_match(p, name));
        inc_ok && !exc_hit
    }
}

/// One-shot convenience: parse + match.
pub fn mask_matches(spec: &str, name: &str) -> bool {
    MaskSet::parse(spec).matches(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_basics() {
        assert!(glob_match("*.log", "a.log"));
        assert!(glob_match("*.log", "A.LOG")); // case-insensitive
        assert!(!glob_match("*.log", "a.txt"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(glob_match("*", "anything"));
        assert!(!glob_match("*.log", "x.log.tmp"));
    }

    #[test]
    fn empty_spec_matches_everything() {
        let m = MaskSet::parse("");
        assert!(m.is_empty());
        assert!(m.matches("whatever.txt"));
        assert!(MaskSet::parse("  ;  ").matches(".git"));
    }

    #[test]
    fn include_only() {
        let m = MaskSet::parse("*.log");
        assert!(m.matches("server.log"));
        assert!(!m.matches("server.txt"));
    }

    #[test]
    fn exclude_only() {
        let m = MaskSet::parse("!.git*");
        assert!(!m.matches(".gitignore"));
        assert!(m.matches("readme.md"));
    }

    #[test]
    fn combined_include_exclude() {
        let m = MaskSet::parse("*.log;!.git*");
        assert!(m.matches("app.log"));
        assert!(!m.matches(".git-log")); // exclusion wins
        assert!(!m.matches("app.txt"));  // no include hit
    }

    #[test]
    fn negation_wins_over_include() {
        let m = MaskSet::parse("*.txt;!secret*");
        assert!(!m.matches("secret.txt"));
        assert!(m.matches("notes.txt"));
    }

    #[test]
    fn multiple_includes_and_empty_segments() {
        let m = MaskSet::parse(";;*.log;;*.tmp;");
        assert!(m.matches("a.log"));
        assert!(m.matches("b.tmp"));
        assert!(!m.matches("c.txt"));
    }

    #[test]
    fn one_shot_helper_agrees() {
        assert!(mask_matches("*.log;!.git*", "x.log"));
        assert!(!mask_matches("*.log;!.git*", ".git-log"));
    }
}
