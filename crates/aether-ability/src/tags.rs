//! Hierarchical gameplay tags, containers, reference-counted tag maps, and tag queries.
//!
//! Modeled after Unreal Engine's `FGameplayTag` / `FGameplayTagContainer` /
//! `FGameplayTagCountContainer`, with strict ASCII validation and deterministic `BTree` storage.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Error returned when parsing an invalid hierarchical gameplay tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagError {
    /// The rejected raw tag string.
    pub raw: String,
    /// Human-readable reason the tag was rejected.
    pub reason: &'static str,
}

impl fmt::Display for TagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid gameplay tag '{}': {}", self.raw, self.reason)
    }
}

impl std::error::Error for TagError {}

/// A hierarchical dot-delimited gameplay tag such as `Combat.Damage.Fire`.
///
/// Segments must be non-empty ASCII identifiers composed of `[A-Za-z0-9_-]`.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct GameplayTag(String);

impl GameplayTag {
    /// Validate and construct a hierarchical gameplay tag.
    pub fn parse(raw: impl Into<String>) -> Result<Self, TagError> {
        let s = raw.into();
        validate_tag_str(&s)?;
        Ok(Self(s))
    }

    /// Construct a tag without validation (intended for data-load paths that report
    /// `aether-diag` errors separately via [`Self::validate`]).
    pub fn new_unchecked(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Validate that this tag conforms to hierarchical dot-delimited tag syntax.
    pub fn validate(&self) -> Result<(), TagError> {
        validate_tag_str(&self.0)
    }

    /// Underlying tag string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Iterate over dot-separated hierarchy segments (e.g. `["Combat", "Damage", "Fire"]`).
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('.')
    }

    /// Depth of the tag (1 for `"Combat"`, 3 for `"Combat.Damage.Fire"`).
    pub fn depth(&self) -> usize {
        if self.0.is_empty() {
            0
        } else {
            self.0.split('.').count()
        }
    }

    /// Direct parent tag, or `None` if this is a root tag.
    pub fn parent(&self) -> Option<Self> {
        let idx = self.0.rfind('.')?;
        Some(Self(self.0[..idx].to_string()))
    }

    /// All ancestor tags from root down to `self` (inclusive).
    pub fn hierarchy(&self) -> Vec<Self> {
        let mut out = Vec::new();
        for (idx, ch) in self.0.char_indices() {
            if ch == '.' {
                out.push(Self(self.0[..idx].to_string()));
            }
        }
        if !self.0.is_empty() {
            out.push(self.clone());
        }
        out
    }

    /// Exact equality match (GAS `MatchesTagExact`).
    pub fn matches_exact(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    /// Hierarchical match (GAS `MatchesTag`): returns `true` when `self` equals
    /// `parent_or_exact` or is a descendant of it.
    ///
    /// Example: `Combat.Damage.Fire.matches("Combat.Damage")` is `true`, whereas
    /// `Combat.Damage.matches("Combat.Damage.Fire")` is `false`.
    pub fn matches(&self, parent_or_exact: &Self) -> bool {
        if self.0 == parent_or_exact.0 {
            return true;
        }
        self.0
            .strip_prefix(parent_or_exact.0.as_str())
            .is_some_and(|rest| rest.starts_with('.'))
    }
}

impl fmt::Display for GameplayTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for GameplayTag {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Validate raw tag text: non-empty, dot-separated non-empty `[A-Za-z0-9_-]` segments, max 128 chars.
pub fn validate_tag_str(raw: &str) -> Result<(), TagError> {
    if raw.is_empty() {
        return Err(TagError {
            raw: raw.to_string(),
            reason: "tag cannot be empty",
        });
    }
    if raw.len() > 128 {
        return Err(TagError {
            raw: raw.to_string(),
            reason: "tag exceeds 128 bytes",
        });
    }
    for segment in raw.split('.') {
        if segment.is_empty() {
            return Err(TagError {
                raw: raw.to_string(),
                reason: "tag contains an empty segment (leading, trailing, or consecutive dot)",
            });
        }
        if !segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(TagError {
                raw: raw.to_string(),
                reason: "tag segments may only contain ASCII letters, digits, '_' or '-'",
            });
        }
    }
    Ok(())
}

/// Deterministic ordered set of [`GameplayTag`] values (GAS `FGameplayTagContainer`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct GameplayTagContainer {
    tags: BTreeSet<GameplayTag>,
}

impl GameplayTagContainer {
    /// Create an empty container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a container from validated tag strings.
    pub fn from_strs(tags: &[&str]) -> Result<Self, TagError> {
        let mut set = BTreeSet::new();
        for raw in tags {
            set.insert(GameplayTag::parse(*raw)?);
        }
        Ok(Self { tags: set })
    }

    /// Insert a tag. Returns `true` if the tag was newly inserted.
    pub fn insert(&mut self, tag: GameplayTag) -> bool {
        self.tags.insert(tag)
    }

    /// Remove an exact tag. Returns `true` if present.
    pub fn remove(&mut self, tag: &GameplayTag) -> bool {
        self.tags.remove(tag)
    }

    /// True if the container holds no tags.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// Number of explicitly stored tags.
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// Iterate over all explicitly stored tags in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = &GameplayTag> {
        self.tags.iter()
    }

    /// Hierarchical membership check (GAS `HasTag`): true if any tag in `self`
    /// equals `tag` or is a descendant of `tag`.
    pub fn has_tag(&self, tag: &GameplayTag) -> bool {
        self.tags.iter().any(|held| held.matches(tag))
    }

    /// Exact membership check (GAS `HasTagExact`).
    pub fn has_tag_exact(&self, tag: &GameplayTag) -> bool {
        self.tags.contains(tag)
    }

    /// True if `self` hierarchically matches every tag in `required`.
    /// An empty `required` container is always satisfied.
    pub fn has_all(&self, required: &Self) -> bool {
        required.tags.iter().all(|req| self.has_tag(req))
    }

    /// True if `self` contains every tag in `required` exactly.
    pub fn has_all_exact(&self, required: &Self) -> bool {
        required.tags.iter().all(|req| self.has_tag_exact(req))
    }

    /// True if `self` hierarchically matches at least one tag in `other`.
    /// Returns `false` when `other` is empty.
    pub fn has_any(&self, other: &Self) -> bool {
        other.tags.iter().any(|needle| self.has_tag(needle))
    }

    /// True if `self` contains at least one tag in `other` exactly.
    pub fn has_any_exact(&self, other: &Self) -> bool {
        other.tags.iter().any(|needle| self.has_tag_exact(needle))
    }

    /// True if `self` matches none of the tags in `blocked`.
    pub fn has_none(&self, blocked: &Self) -> bool {
        !self.has_any(blocked)
    }

    /// Evaluate a composable [`TagQuery`] against this container.
    pub fn matches_query(&self, query: &TagQuery) -> bool {
        query.matches_container(self)
    }

    /// Return a new container containing all tags from both `self` and `other`.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            tags: self.tags.union(&other.tags).cloned().collect(),
        }
    }

    /// Mix this container canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update((self.tags.len() as u64).to_le_bytes());
        for tag in &self.tags {
            let bytes = tag.as_str().as_bytes();
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
    }
}

impl FromIterator<GameplayTag> for GameplayTagContainer {
    fn from_iter<T: IntoIterator<Item = GameplayTag>>(iter: T) -> Self {
        Self {
            tags: iter.into_iter().collect(),
        }
    }
}

impl<'a> IntoIterator for &'a GameplayTagContainer {
    type Item = &'a GameplayTag;
    type IntoIter = std::collections::btree_set::Iter<'a, GameplayTag>;

    fn into_iter(self) -> Self::IntoIter {
        self.tags.iter()
    }
}

/// Composable boolean tag query expression (GAS `FGameplayTagQuery`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TagQuery {
    /// Matches if all specified tags are present hierarchically.
    All {
        /// Tags that must all match.
        tags: GameplayTagContainer,
    },
    /// Matches if at least one specified tag is present hierarchically.
    Any {
        /// Tags of which at least one must match.
        tags: GameplayTagContainer,
    },
    /// Matches if none of the specified tags are present hierarchically.
    None {
        /// Tags that must not match.
        tags: GameplayTagContainer,
    },
    /// Logical conjunction of sub-queries.
    And {
        /// Sub-queries that must all succeed.
        queries: Vec<TagQuery>,
    },
    /// Logical disjunction of sub-queries.
    Or {
        /// Sub-queries of which at least one must succeed.
        queries: Vec<TagQuery>,
    },
    /// Logical negation of a sub-query.
    Not {
        /// Sub-query to negate.
        query: Box<TagQuery>,
    },
}

impl TagQuery {
    /// Evaluate against a [`GameplayTagContainer`].
    pub fn matches_container(&self, container: &GameplayTagContainer) -> bool {
        match self {
            Self::All { tags } => container.has_all(tags),
            Self::Any { tags } => container.has_any(tags),
            Self::None { tags } => container.has_none(tags),
            Self::And { queries } => queries.iter().all(|q| q.matches_container(container)),
            Self::Or { queries } => queries.iter().any(|q| q.matches_container(container)),
            Self::Not { query } => !query.matches_container(container),
        }
    }

    /// Evaluate against a [`TagCountMap`].
    pub fn matches_counts(&self, counts: &TagCountMap) -> bool {
        match self {
            Self::All { tags } => counts.has_all(tags),
            Self::Any { tags } => counts.has_any(tags),
            Self::None { tags } => !counts.has_any(tags),
            Self::And { queries } => queries.iter().all(|q| q.matches_counts(counts)),
            Self::Or { queries } => queries.iter().any(|q| q.matches_counts(counts)),
            Self::Not { query } => !query.matches_counts(counts),
        }
    }

    /// Iterate over every tag referenced by this query (used by pack validation).
    pub fn visit_tags(&self, f: &mut impl FnMut(&GameplayTag)) {
        match self {
            Self::All { tags } | Self::Any { tags } | Self::None { tags } => {
                for tag in tags.iter() {
                    f(tag);
                }
            }
            Self::And { queries } | Self::Or { queries } => {
                for q in queries {
                    q.visit_tags(f);
                }
            }
            Self::Not { query } => query.visit_tags(f),
        }
    }
}

/// Required and blocked tag gates (GAS `FGameplayTagRequirements`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TagRequirements {
    /// All of these tags must match (hierarchically unless `exact` is true).
    pub require_tags: GameplayTagContainer,
    /// None of these tags may match (hierarchically unless `exact` is true).
    pub blocked_tags: GameplayTagContainer,
    /// Optional composable tag query that must also evaluate to `true`.
    pub query: Option<TagQuery>,
    /// When `true`, `require_tags` and `blocked_tags` use exact tag matching.
    pub exact: bool,
}

impl TagRequirements {
    /// True if no tag requirements or blocks are configured.
    pub fn is_empty(&self) -> bool {
        self.require_tags.is_empty() && self.blocked_tags.is_empty() && self.query.is_none()
    }

    /// Check whether `counts` satisfies all required, blocked, and query predicates.
    pub fn is_satisfied_by(&self, counts: &TagCountMap) -> bool {
        let req_ok = if self.exact {
            self.require_tags.iter().all(|t| counts.has_tag_exact(t))
        } else {
            counts.has_all(&self.require_tags)
        };
        if !req_ok {
            return false;
        }
        let blk_hit = if self.exact {
            self.blocked_tags.iter().any(|t| counts.has_tag_exact(t))
        } else {
            counts.has_any(&self.blocked_tags)
        };
        if blk_hit {
            return false;
        }
        if let Some(q) = &self.query {
            if !q.matches_counts(counts) {
                return false;
            }
        }
        true
    }

    /// Visit every tag referenced inside these requirements.
    pub fn visit_tags(&self, f: &mut impl FnMut(&GameplayTag)) {
        for tag in self.require_tags.iter() {
            f(tag);
        }
        for tag in self.blocked_tags.iter() {
            f(tag);
        }
        if let Some(q) = &self.query {
            q.visit_tags(f);
        }
    }
}

/// Result of mutating a tag count in [`TagCountMap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagCountChange {
    /// Exact count before mutation.
    pub old_count: u32,
    /// Exact count after mutation.
    pub new_count: u32,
}

impl TagCountChange {
    /// True when the tag transitioned from absent (`0`) to present (`> 0`).
    pub fn became_present(self) -> bool {
        self.old_count == 0 && self.new_count > 0
    }

    /// True when the tag transitioned from present (`> 0`) to absent (`0`).
    pub fn became_absent(self) -> bool {
        self.old_count > 0 && self.new_count == 0
    }
}

/// Reference-counted tag storage (GAS `FGameplayTagCountContainer`).
///
/// Multiple sources (loose tags, active effects, active abilities, cooldowns) can grant
/// the same tag concurrently; the tag remains active until all sources release it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagCountMap {
    counts: BTreeMap<GameplayTag, u32>,
}

impl TagCountMap {
    /// Create an empty tag count map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `delta` references for `tag`. Adding `0` is a no-op.
    pub fn add(&mut self, tag: GameplayTag, delta: u32) -> TagCountChange {
        if delta == 0 {
            let cur = self.count_exact(&tag);
            return TagCountChange {
                old_count: cur,
                new_count: cur,
            };
        }
        let entry = self.counts.entry(tag).or_insert(0);
        let old_count = *entry;
        let new_count = old_count.saturating_add(delta);
        *entry = new_count;
        TagCountChange {
            old_count,
            new_count,
        }
    }

    /// Remove up to `delta` references for `tag`, pruning zero entries.
    pub fn remove(&mut self, tag: &GameplayTag, delta: u32) -> TagCountChange {
        let Some(&old_count) = self.counts.get(tag) else {
            return TagCountChange {
                old_count: 0,
                new_count: 0,
            };
        };
        if delta == 0 {
            return TagCountChange {
                old_count,
                new_count: old_count,
            };
        }
        let new_count = old_count.saturating_sub(delta);
        if new_count == 0 {
            self.counts.remove(tag);
        } else if let Some(slot) = self.counts.get_mut(tag) {
            *slot = new_count;
        }
        TagCountChange {
            old_count,
            new_count,
        }
    }

    /// Exact reference count of `tag`.
    pub fn count_exact(&self, tag: &GameplayTag) -> u32 {
        self.counts.get(tag).copied().unwrap_or(0)
    }

    /// Sum of reference counts across `tag` and all its descendants.
    pub fn count_matching(&self, tag: &GameplayTag) -> u32 {
        self.counts
            .iter()
            .filter(|(k, _)| k.matches(tag))
            .fold(0u32, |acc, (_, &c)| acc.saturating_add(c))
    }

    /// Hierarchical check: true if `tag` or any descendant has count > 0.
    pub fn has_tag(&self, tag: &GameplayTag) -> bool {
        self.counts.keys().any(|held| held.matches(tag))
    }

    /// Exact check: true if `tag` itself has count > 0.
    pub fn has_tag_exact(&self, tag: &GameplayTag) -> bool {
        self.counts.get(tag).is_some_and(|&c| c > 0)
    }

    /// True if all tags in `required` match hierarchically.
    pub fn has_all(&self, required: &GameplayTagContainer) -> bool {
        required.iter().all(|req| self.has_tag(req))
    }

    /// True if any tag in `other` matches hierarchically.
    pub fn has_any(&self, other: &GameplayTagContainer) -> bool {
        other.iter().any(|needle| self.has_tag(needle))
    }

    /// Snapshot of all active exact tags as a [`GameplayTagContainer`].
    pub fn to_container(&self) -> GameplayTagContainer {
        self.counts.keys().cloned().collect()
    }

    /// Iterate over `(tag, count)` pairs in canonical sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&GameplayTag, u32)> {
        self.counts.iter().map(|(k, &v)| (k, v))
    }

    /// Number of distinct active exact tags.
    pub fn len(&self) -> usize {
        self.counts.len()
    }

    /// True when no tags are active.
    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    /// Validate internal invariant (no zero counts stored).
    pub(crate) fn has_zero_entries(&self) -> bool {
        self.counts.values().any(|&c| c == 0)
    }

    /// Mix canonical tag counts into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update((self.counts.len() as u64).to_le_bytes());
        for (tag, &count) in &self.counts {
            let bytes = tag.as_str().as_bytes();
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
            hasher.update(count.to_le_bytes());
        }
    }
}
