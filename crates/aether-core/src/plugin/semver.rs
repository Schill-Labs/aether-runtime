//! Minimal semantic-version parser and range matcher for plugin manifests.
//!
//! Supported range grammar (comma = AND): `*`, `1.2.3` (caret), `^1.2`, `~1.2.3`, `>=0.9`,
//! `>0.9`, `<=1.0`, `<0.11`, `=1.2.3`. Missing minor/patch parts count as zero. A pre-release
//! version only satisfies a range that itself names a pre-release.

use std::cmp::Ordering;
use std::fmt;

/// A `major.minor.patch[-pre]` version.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
}

impl Version {
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self { major, minor, patch, pre: String::new() }
    }

    /// Parse a full or partial version; returns the version and how many numeric parts were given.
    fn parse_partial(text: &str) -> Result<(Self, usize), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty version".to_string());
        }
        let (core, pre) = match text.split_once('-') {
            Some((c, p)) => (c, p.to_string()),
            None => (text, String::new()),
        };
        let mut nums = [0u64; 3];
        let mut n = 0usize;
        for part in core.split('.') {
            if n >= 3 {
                return Err(format!("version '{text}' has more than three numeric parts"));
            }
            nums[n] = part
                .parse::<u64>()
                .map_err(|_| format!("version '{text}' has a non-numeric part '{part}'"))?;
            n += 1;
        }
        Ok((Self { major: nums[0], minor: nums[1], patch: nums[2], pre }, n))
    }

    /// Parse an exact `major.minor.patch[-pre]` version (all three parts required).
    pub fn parse(text: &str) -> Result<Self, String> {
        let (v, n) = Self::parse_partial(text)?;
        if n != 3 {
            return Err(format!("version '{text}' must have major.minor.patch"));
        }
        Ok(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Ge,
    Gt,
    Le,
    Lt,
    Eq,
}

/// A parsed version range such as `>=0.9, <0.11` or `^1.2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    text: String,
    comps: Vec<(Op, Version)>,
    allows_pre: bool,
}

impl VersionReq {
    /// The range that matches every release version.
    pub fn any() -> Self {
        Self { text: "*".to_string(), comps: Vec::new(), allows_pre: false }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed == "*" {
            return Ok(Self { text: "*".to_string(), ..Self::any() });
        }
        let mut comps = Vec::new();
        for raw in trimmed.split(',') {
            let part = raw.trim();
            if part.is_empty() {
                return Err(format!("empty comparator in version range '{text}'"));
            }
            let (op, rest) = if let Some(r) = part.strip_prefix(">=") {
                (Some(Op::Ge), r)
            } else if let Some(r) = part.strip_prefix("<=") {
                (Some(Op::Le), r)
            } else if let Some(r) = part.strip_prefix('>') {
                (Some(Op::Gt), r)
            } else if let Some(r) = part.strip_prefix('<') {
                (Some(Op::Lt), r)
            } else if let Some(r) = part.strip_prefix('=') {
                (Some(Op::Eq), r)
            } else {
                (None, part)
            };
            if let Some(op) = op {
                let (v, _) = Version::parse_partial(rest)?;
                comps.push((op, v));
                continue;
            }
            let (kind, rest) = if let Some(r) = part.strip_prefix('~') {
                ('~', r)
            } else if let Some(r) = part.strip_prefix('^') {
                ('^', r)
            } else {
                ('^', part)
            };
            let (v, n) = Version::parse_partial(rest)?;
            let upper = match kind {
                '~' => {
                    if n >= 2 {
                        Version::new(v.major, v.minor + 1, 0)
                    } else {
                        Version::new(v.major + 1, 0, 0)
                    }
                }
                _ => {
                    if v.major > 0 || n == 1 {
                        Version::new(v.major + 1, 0, 0)
                    } else if v.minor > 0 || n == 2 {
                        Version::new(0, v.minor + 1, 0)
                    } else {
                        Version::new(0, 0, v.patch + 1)
                    }
                }
            };
            comps.push((Op::Ge, v));
            comps.push((Op::Lt, upper));
        }
        let allows_pre = comps.iter().any(|(_, v)| !v.pre.is_empty());
        Ok(Self { text: trimmed.to_string(), comps, allows_pre })
    }

    pub fn matches(&self, v: &Version) -> bool {
        if !v.pre.is_empty() && !self.allows_pre {
            return false;
        }
        self.comps.iter().all(|(op, bound)| match op {
            Op::Ge => v >= bound,
            Op::Gt => v > bound,
            Op::Le => v <= bound,
            Op::Lt => v < bound,
            Op::Eq => v == bound,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(req: &str, ver: &str) -> bool {
        VersionReq::parse(req).unwrap().matches(&Version::parse(ver).unwrap())
    }

    #[test]
    fn caret_tilde_and_ranges() {
        assert!(ok("^1.2", "1.9.0"));
        assert!(!ok("^1.2", "2.0.0"));
        assert!(!ok("^1.2", "1.1.9"));
        assert!(ok("^0.2.3", "0.2.9"));
        assert!(!ok("^0.2.3", "0.3.0"));
        assert!(ok("~1.2.3", "1.2.9"));
        assert!(!ok("~1.2.3", "1.3.0"));
        assert!(ok(">=0.9, <0.11", "0.10.4"));
        assert!(!ok(">=0.9, <0.11", "0.11.0"));
        assert!(ok("1.4.0", "1.4.7"));
        assert!(ok("=1.4.0", "1.4.0"));
        assert!(!ok("=1.4.0", "1.4.1"));
        assert!(ok("*", "9.9.9"));
    }

    #[test]
    fn prerelease_ordering_and_matching() {
        assert!(Version::parse("1.0.0-beta").unwrap() < Version::parse("1.0.0").unwrap());
        assert!(!ok("^1.0", "1.1.0-beta"));
        assert!(ok(">=1.1.0-beta", "1.1.0-beta"));
    }

    #[test]
    fn parse_errors_are_clear() {
        assert!(Version::parse("1.2").unwrap_err().contains("major.minor.patch"));
        assert!(VersionReq::parse(">=x.1").unwrap_err().contains("non-numeric"));
        assert!(VersionReq::parse("1.0,,2").is_err());
    }
}
