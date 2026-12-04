//! Pure-Rust narrative system: `.ink.json` & `.yarn` importers, deterministic `DialogueRunner`,
//! cycle-safe `QuestGraph`, `LocaleTable` integration, and `NarrativeState` for `UnifiedScene`.

use crate::scene::{DialogueChoiceSpec, DialogueNodeSpec, DialogueTree, LocaleTable};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Typed narrative variable value stored in [`DialogueRunner`] and [`NarrativeState`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NarrativeValue {
    Bool(bool),
    Number(f32),
    Text(String),
}

impl NarrativeValue {
    pub fn as_f32(&self) -> f32 {
        match self {
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(n) => *n,
            Self::Text(s) => s.trim().parse::<f32>().unwrap_or(0.0),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0,
            Self::Text(s) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        }
    }

    pub fn as_text(&self) -> String {
        match self {
            Self::Bool(b) => b.to_string(),
            Self::Number(n) => {
                if n.fract() == 0.0 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            Self::Text(s) => s.clone(),
        }
    }
}

/// Lifecycle state for a node in [`QuestGraph`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestStatus {
    #[default]
    Locked,
    Active,
    Completed,
    Failed,
}

impl QuestStatus {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "locked" => Ok(Self::Locked),
            "active" => Ok(Self::Active),
            "completed" | "complete" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            other => Err(format!(
                "invalid quest status '{other}' (expected locked|active|completed|failed)"
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

impl std::str::FromStr for QuestStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        QuestStatus::from_str(s)
    }
}

/// Single quest entry inside [`QuestGraph`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestNode {
    pub id: String,
    pub title: String,
    pub status: QuestStatus,
    pub objectives: Vec<String>,
    pub prerequisites: Vec<String>,
    pub unlocks: Vec<String>,
}

/// Directed acyclic quest dependency graph with cycle detection and deterministic hashing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestGraph {
    pub quests: BTreeMap<String, QuestNode>,
    pub edges: BTreeMap<String, BTreeSet<String>>,
}

impl QuestGraph {
    pub fn is_empty(&self) -> bool {
        self.quests.is_empty() && self.edges.is_empty()
    }

    pub fn add_quest(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
        objectives: Vec<String>,
        status: QuestStatus,
    ) -> Result<(), String> {
        let id = id.into().trim().to_string();
        if id.is_empty() {
            return Err("quest id must not be empty".to_string());
        }
        let title = title.into().trim().to_string();
        let effective_title = if title.is_empty() { id.clone() } else { title };
        if let Some(existing) = self.quests.get_mut(&id) {
            existing.title = effective_title;
            if !objectives.is_empty() {
                existing.objectives = objectives;
            }
            existing.status = status;
        } else {
            self.quests.insert(
                id.clone(),
                QuestNode {
                    id,
                    title: effective_title,
                    status,
                    objectives,
                    prerequisites: Vec::new(),
                    unlocks: Vec::new(),
                },
            );
        }
        Ok(())
    }

    fn ensure_quest_entry(&mut self, id: &str) {
        if !self.quests.contains_key(id) {
            self.quests.insert(
                id.to_string(),
                QuestNode {
                    id: id.to_string(),
                    title: id.to_string(),
                    status: QuestStatus::Locked,
                    objectives: Vec::new(),
                    prerequisites: Vec::new(),
                    unlocks: Vec::new(),
                },
            );
        }
    }

    fn can_reach(&self, start: &str, target: &str) -> bool {
        let mut stack = vec![start.to_string()];
        let mut visited = BTreeSet::new();
        while let Some(cur) = stack.pop() {
            if cur == target {
                return true;
            }
            if !visited.insert(cur.clone()) {
                continue;
            }
            if let Some(neighbors) = self.edges.get(&cur) {
                for next in neighbors {
                    if !visited.contains(next) {
                        stack.push(next.clone());
                    }
                }
            }
        }
        false
    }

    /// Add directed dependency edge `from -> to` (`from` unlocks `to`), rejecting self-loops and cycles.
    pub fn add_edge(&mut self, from: &str, to: &str) -> Result<(), String> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() {
            return Err("quest edge endpoints must not be empty".to_string());
        }
        if from == to {
            return Err(format!("cycle detected: self-loop on quest '{from}'"));
        }
        if self.can_reach(to, from) {
            return Err(format!(
                "cycle detected: adding edge '{from}' -> '{to}' creates a cycle"
            ));
        }
        self.ensure_quest_entry(from);
        self.ensure_quest_entry(to);
        self.edges
            .entry(from.to_string())
            .or_default()
            .insert(to.to_string());
        if let Some(src) = self.quests.get_mut(from) {
            if !src.unlocks.iter().any(|u| u == to) {
                src.unlocks.push(to.to_string());
                src.unlocks.sort();
            }
        }
        if let Some(dst) = self.quests.get_mut(to) {
            if !dst.prerequisites.iter().any(|p| p == from) {
                dst.prerequisites.push(from.to_string());
                dst.prerequisites.sort();
            }
        }
        Ok(())
    }

    /// Advance a quest to `status`, enforcing an explicit state-transition matrix and DAG prerequisites.
    pub fn advance(&mut self, quest_id: &str, status: QuestStatus) -> Result<(), String> {
        let quest_id = quest_id.trim();
        if quest_id.is_empty() {
            return Err("quest_id must not be empty".to_string());
        }
        let Some(node) = self.quests.get(quest_id) else {
            return Err(format!("unknown quest '{quest_id}'"));
        };
        let current = node.status;
        match (current, status) {
            (QuestStatus::Locked, QuestStatus::Locked)
            | (QuestStatus::Active, QuestStatus::Active)
            | (QuestStatus::Completed, QuestStatus::Completed)
            | (QuestStatus::Failed, QuestStatus::Failed) => return Ok(()),
            (QuestStatus::Completed, _) | (QuestStatus::Failed, _) => {
                return Err(format!(
                    "cannot transition quest '{quest_id}' out of terminal state '{}' to '{}'",
                    current.as_str(),
                    status.as_str()
                ));
            }
            (QuestStatus::Locked, QuestStatus::Failed) => {
                return Err(format!(
                    "cannot transition quest '{quest_id}' from 'locked' to 'failed': locked quests must be unlocked before failing"
                ));
            }
            (QuestStatus::Active, QuestStatus::Locked) => {
                return Err(format!(
                    "cannot transition quest '{quest_id}' from 'active' to 'locked'"
                ));
            }
            (QuestStatus::Locked, QuestStatus::Active)
            | (QuestStatus::Locked, QuestStatus::Completed)
            | (QuestStatus::Active, QuestStatus::Completed)
            | (QuestStatus::Active, QuestStatus::Failed) => {}
        }
        if matches!(status, QuestStatus::Active | QuestStatus::Completed) {
            for prereq in &node.prerequisites {
                let prereq_done = self
                    .quests
                    .get(prereq)
                    .is_some_and(|p| p.status == QuestStatus::Completed);
                if !prereq_done {
                    return Err(format!(
                        "cannot advance quest '{quest_id}' to '{}': prerequisite '{prereq}' is not completed",
                        status.as_str()
                    ));
                }
            }
        }
        if let Some(node) = self.quests.get_mut(quest_id) {
            node.status = status;
        }
        if status == QuestStatus::Completed {
            let candidates: Vec<String> = self
                .edges
                .get(quest_id)
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            for next_id in candidates {
                let all_prereqs_done = self.quests.get(&next_id).is_some_and(|n| {
                    n.status == QuestStatus::Locked
                        && n.prerequisites.iter().all(|p| {
                            self.quests
                                .get(p)
                                .is_some_and(|pn| pn.status == QuestStatus::Completed)
                        })
                });
                if all_prereqs_done {
                    if let Some(next_node) = self.quests.get_mut(&next_id) {
                        next_node.status = QuestStatus::Active;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn advance_str(&mut self, quest_id: &str, status: &str) -> Result<(), String> {
        let parsed = QuestStatus::from_str(status)?;
        self.advance(quest_id, parsed)
    }

    pub fn deterministic_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for q in self.quests.values() {
            fnv_mix(&mut h, b"q:");
            fnv_mix(&mut h, q.id.as_bytes());
            fnv_mix(&mut h, b":");
            fnv_mix(&mut h, q.title.as_bytes());
            fnv_mix(&mut h, b":");
            fnv_mix(&mut h, q.status.as_str().as_bytes());
            for obj in &q.objectives {
                fnv_mix(&mut h, b"|o:");
                fnv_mix(&mut h, obj.as_bytes());
            }
            for pre in &q.prerequisites {
                fnv_mix(&mut h, b"|p:");
                fnv_mix(&mut h, pre.as_bytes());
            }
        }
        for (from, tos) in &self.edges {
            for to in tos {
                fnv_mix(&mut h, b"e:");
                fnv_mix(&mut h, from.as_bytes());
                fnv_mix(&mut h, b"->");
                fnv_mix(&mut h, to.as_bytes());
            }
        }
        h
    }
}

/// Side-effect attached to a dialogue node entry or choice selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NarrativeEffect {
    SetVar { name: String, value: NarrativeValue },
    AddVar { name: String, delta: f32 },
    SetQuest { quest_id: String, status: QuestStatus },
}

/// Choice summary returned in [`DialogueStepSnapshot`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueChoiceSnapshot {
    pub index: usize,
    pub id: String,
    pub text: String,
    pub next_node: Option<String>,
}

/// Serializable snapshot of the live dialogue/narrative state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueStepSnapshot {
    pub ok: bool,
    pub story_title: String,
    pub current_node: Option<String>,
    pub speaker: String,
    pub text: String,
    pub response_text: Option<String>,
    pub choices: Vec<DialogueChoiceSnapshot>,
    pub vars: BTreeMap<String, NarrativeValue>,
    pub quests: BTreeMap<String, QuestStatus>,
    pub tags: Vec<String>,
    pub completed: bool,
    pub history: Vec<String>,
}

/// Result of importing a `.ink.json` or `.yarn` story before loading into [`NarrativeState`].
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedStory {
    pub story_title: String,
    pub dialogue_tree: DialogueTree,
    pub initial_vars: BTreeMap<String, NarrativeValue>,
    pub node_effects: BTreeMap<String, Vec<NarrativeEffect>>,
    pub choice_effects: BTreeMap<(String, String), Vec<NarrativeEffect>>,
    pub choice_responses: BTreeMap<(String, String), String>,
    pub node_tags: BTreeMap<String, Vec<String>>,
    pub quests: QuestGraph,
    pub locale: LocaleTable,
}

/// Pure-Rust `.ink.json` importer (no `inkling` dependency).
pub struct InkImporter;

impl InkImporter {
    pub fn from_json_str(input: &str) -> Result<ImportedStory, String> {
        let root_val: Value = serde_json::from_str(input)
            .map_err(|e| format!("invalid .ink.json JSON: {e}"))?;
        let obj = root_val
            .as_object()
            .ok_or_else(|| "invalid .ink.json: top-level value must be a JSON object".to_string())?;
        let ink_ver = obj
            .get("inkVersion")
            .ok_or_else(|| "invalid .ink.json: missing 'inkVersion' field".to_string())?;
        if !ink_ver.is_number() {
            return Err("invalid .ink.json: 'inkVersion' must be a number".to_string());
        }
        let root_arr = obj
            .get("root")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "invalid .ink.json: missing or non-array 'root' field".to_string())?;

        let mut story_title = String::from("InkStory");
        let mut initial_vars: BTreeMap<String, NarrativeValue> = BTreeMap::new();
        let mut tree = DialogueTree::default();
        let mut node_effects: BTreeMap<String, Vec<NarrativeEffect>> = BTreeMap::new();
        let mut choice_effects: BTreeMap<(String, String), Vec<NarrativeEffect>> = BTreeMap::new();
        let mut choice_responses: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut node_tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut quests = QuestGraph::default();
        let mut locale = LocaleTable::new("en-US");

        // Discover root initial divert (e.g. {"^->": "start"} or {"->": "start"})
        let mut preferred_root: Option<String> = None;
        if let Some(first) = root_arr.first() {
            preferred_root = find_ink_divert(first);
        }

        // Collect all named knot containers from any object entries inside `root`.
        let mut knot_entries: Vec<(String, &Value)> = Vec::new();
        for item in root_arr {
            if let Some(dict) = item.as_object() {
                for (k, v) in dict {
                    if k.starts_with('#') {
                        continue;
                    }
                    knot_entries.push((k.clone(), v));
                }
            }
        }

        if knot_entries.is_empty() {
            return Err("invalid .ink.json: 'root' contains no dialogue knots".to_string());
        }

        for (knot_name, knot_val) in &knot_entries {
            if knot_name == "global decl" {
                if let Some(arr) = knot_val.as_array() {
                    extract_ink_global_decls(arr, &mut initial_vars);
                    if let Some(NarrativeValue::Text(t)) = initial_vars.get("story_title") {
                        if !t.is_empty() {
                            story_title = t.clone();
                        }
                    }
                }
                continue;
            }
            if let Some(arr) = knot_val.as_array() {
                parse_ink_knot(
                    knot_name,
                    arr,
                    &mut tree,
                    &mut node_effects,
                    &mut choice_effects,
                    &mut choice_responses,
                    &mut node_tags,
                    &mut quests,
                    &mut locale,
                );
            }
        }

        if tree.nodes.is_empty() {
            return Err("invalid .ink.json: no dialogue nodes parsed".to_string());
        }

        if let Some(pref) = preferred_root {
            if tree.nodes.contains_key(&pref) {
                tree.root_node = pref;
            }
        }
        if tree.root_node.is_empty() || !tree.nodes.contains_key(&tree.root_node) {
            if tree.nodes.contains_key("start") {
                tree.root_node = "start".to_string();
            } else if let Some(first_key) = tree.nodes.keys().min().cloned() {
                tree.root_node = first_key;
            }
        }

        Ok(ImportedStory {
            story_title,
            dialogue_tree: tree,
            initial_vars,
            node_effects,
            choice_effects,
            choice_responses,
            node_tags,
            quests,
            locale,
        })
    }
}

fn find_ink_divert(val: &Value) -> Option<String> {
    match val {
        Value::Object(obj) => {
            if let Some(target) = obj.get("^->").or_else(|| obj.get("->")).and_then(|v| v.as_str()) {
                if !target.starts_with('.') && target != "done" && target != "end" {
                    return Some(target.to_string());
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = find_ink_divert(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn ink_json_to_narrative_val(v: &Value, prev: Option<&Value>) -> Option<NarrativeValue> {
    match v {
        Value::Bool(b) => Some(NarrativeValue::Bool(*b)),
        Value::Number(n) => n.as_f64().map(|f| NarrativeValue::Number(f as f32)),
        Value::String(s) => {
            if s == "/str" {
                if let Some(Value::String(text)) = prev {
                    return Some(NarrativeValue::Text(
                        text.strip_prefix('^').unwrap_or(text).to_string(),
                    ));
                }
            }
            s.strip_prefix('^')
                .map(|stripped| NarrativeValue::Text(stripped.to_string()))
        }
        _ => None,
    }
}

fn extract_ink_global_decls(arr: &[Value], vars: &mut BTreeMap<String, NarrativeValue>) {
    let mut stack: Vec<NarrativeValue> = Vec::new();
    let mut in_str = false;
    let mut str_buf = String::new();
    for item in arr {
        match item {
            Value::String(s) if s == "ev" || s == "/ev" || s == "end" || s == "done" => {}
            Value::String(s) if s == "str" => {
                in_str = true;
                str_buf.clear();
            }
            Value::String(s) if s == "/str" => {
                in_str = false;
                stack.push(NarrativeValue::Text(str_buf.clone()));
            }
            Value::String(s) if in_str => {
                str_buf.push_str(s.strip_prefix('^').unwrap_or(s));
            }
            Value::Bool(b) => stack.push(NarrativeValue::Bool(*b)),
            Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    stack.push(NarrativeValue::Number(f as f32));
                }
            }
            Value::String(s) if s.starts_with('^') => {
                stack.push(NarrativeValue::Text(s[1..].to_string()));
            }
            Value::Object(obj) => {
                if let Some(var_name) = obj.get("VAR=").and_then(|v| v.as_str()) {
                    if let Some(val) = stack.pop() {
                        vars.insert(var_name.to_string(), val);
                    }
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_ink_knot(
    knot_id: &str,
    arr: &[Value],
    tree: &mut DialogueTree,
    node_effects: &mut BTreeMap<String, Vec<NarrativeEffect>>,
    choice_effects: &mut BTreeMap<(String, String), Vec<NarrativeEffect>>,
    choice_responses: &mut BTreeMap<(String, String), String>,
    node_tags: &mut BTreeMap<String, Vec<String>>,
    quests: &mut QuestGraph,
    locale: &mut LocaleTable,
) {
    let mut speaker = String::from("Narrator");
    let mut body_parts: Vec<String> = Vec::new();
    let mut choices: Vec<DialogueChoiceSpec> = Vec::new();
    let mut effects: Vec<NarrativeEffect> = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    let mut stitches: Vec<(String, Vec<Value>)> = Vec::new();
    let mut eval_stack: Vec<NarrativeValue> = Vec::new();
    let mut in_eval = false;
    let mut in_str = false;
    let mut str_buf = String::new();
    let mut fallback_divert: Option<String> = None;

    for (idx, item) in arr.iter().enumerate() {
        match item {
            Value::String(s) => {
                if let Some(tag_body) = s.strip_prefix('#') {
                    tags.push(tag_body.to_string());
                    if let Some(sp) = tag_body.strip_prefix("speaker:") {
                        let sp = sp.trim();
                        if !sp.is_empty() {
                            speaker = sp.to_string();
                        }
                    } else if let Some(qspec) = tag_body.strip_prefix("quest:") {
                        if let Some((qid, qst)) = parse_quest_tag(qspec) {
                            let _ = quests.add_quest(qid.clone(), qid.clone(), Vec::new(), QuestStatus::Locked);
                            effects.push(NarrativeEffect::SetQuest {
                                quest_id: qid,
                                status: qst,
                            });
                        }
                    }
                } else if s == "ev" {
                    in_eval = true;
                    eval_stack.clear();
                } else if s == "/ev" {
                    in_eval = false;
                } else if s == "str" {
                    in_str = true;
                    str_buf.clear();
                } else if s == "/str" {
                    in_str = false;
                    eval_stack.push(NarrativeValue::Text(str_buf.clone()));
                } else if in_eval {
                    if in_str {
                        str_buf.push_str(s.strip_prefix('^').unwrap_or(s));
                    } else if let Some(stripped) = s.strip_prefix('^') {
                        eval_stack.push(NarrativeValue::Text(stripped.to_string()));
                    }
                } else if let Some(text) = s.strip_prefix('^') {
                    body_parts.push(text.to_string());
                } else if s == "\n"
                    && !body_parts.is_empty()
                    && !body_parts.last().is_some_and(|p| p.ends_with('\n'))
                {
                    body_parts.push("\n".to_string());
                }
            }
            Value::Bool(b) if in_eval => {
                eval_stack.push(NarrativeValue::Bool(*b));
            }
            Value::Number(n) if in_eval => {
                if let Some(f) = n.as_f64() {
                    eval_stack.push(NarrativeValue::Number(f as f32));
                }
            }
            Value::Object(obj) => {
                if let Some(var_name) = obj.get("VAR=").and_then(|v| v.as_str()) {
                    let val = eval_stack.pop().or_else(|| {
                        idx.checked_sub(1)
                            .and_then(|p| ink_json_to_narrative_val(&arr[p], idx.checked_sub(2).map(|pp| &arr[pp])))
                    });
                    if let Some(v) = val {
                        effects.push(NarrativeEffect::SetVar {
                            name: var_name.to_string(),
                            value: v,
                        });
                    }
                } else if let Some(target) = obj.get("->").and_then(|v| v.as_str()) {
                    if !target.starts_with('.') && target != "done" && target != "end" {
                        fallback_divert = Some(target.to_string());
                    }
                } else {
                    // Check for named sub-stitch containers inside trailing dictionary
                    for (sub_k, sub_v) in obj {
                        if !sub_k.starts_with('#') && !sub_k.starts_with("c-") {
                            if let Some(sub_arr) = sub_v.as_array() {
                                stitches.push((format!("{knot_id}.{sub_k}"), sub_arr.clone()));
                            }
                        }
                    }
                }
            }
            Value::Array(sub_arr) => {
                if let Some(choice) = parse_ink_choice_array(
                    knot_id,
                    choices.len(),
                    sub_arr,
                    arr,
                    choice_effects,
                    choice_responses,
                    quests,
                ) {
                    let ctext = choice.text_key.clone();
                    let label = extract_ink_choice_label(sub_arr).unwrap_or_else(|| ctext.clone());
                    locale.insert("en-US", &ctext, label);
                    choices.push(choice);
                }
            }
            _ => {}
        }
    }

    if choices.is_empty() {
        if let Some(target) = fallback_divert {
            let cid = "continue".to_string();
            let tkey = format!("{knot_id}.choice.{cid}");
            locale.insert("en-US", &tkey, "Continue");
            choices.push(DialogueChoiceSpec {
                id: cid,
                text_key: tkey,
                next_node: Some(target),
                required_var: None,
                min_value: 0.0,
            });
        }
    }

    let body = body_parts.concat().trim().to_string();
    let speaker_key = format!("{knot_id}.speaker");
    let body_key = format!("{knot_id}.body");
    locale.insert("en-US", &speaker_key, &speaker);
    locale.insert("en-US", &body_key, &body);

    tree.nodes.insert(
        knot_id.to_string(),
        DialogueNodeSpec {
            id: knot_id.to_string(),
            speaker_key,
            body_key,
            choices,
        },
    );
    if !effects.is_empty() {
        node_effects.insert(knot_id.to_string(), effects);
    }
    if !tags.is_empty() {
        node_tags.insert(knot_id.to_string(), tags);
    }

    for (stitch_id, stitch_arr) in stitches {
        parse_ink_knot(
            &stitch_id,
            &stitch_arr,
            tree,
            node_effects,
            choice_effects,
            choice_responses,
            node_tags,
            quests,
            locale,
        );
    }
}

fn parse_quest_tag(spec: &str) -> Option<(String, QuestStatus)> {
    let mut parts = spec.split(':');
    let qid = parts.next()?.trim();
    let st = parts.next()?.trim();
    if qid.is_empty() {
        return None;
    }
    let status = QuestStatus::from_str(st).ok()?;
    Some((qid.to_string(), status))
}

fn extract_ink_choice_label(sub_arr: &[Value]) -> Option<String> {
    let mut parts = Vec::new();
    let mut in_str = false;
    for item in sub_arr {
        if let Value::String(s) = item {
            if s == "str" {
                in_str = true;
            } else if s == "/str" {
                in_str = false;
                if !parts.is_empty() {
                    break;
                }
            } else if in_str {
                parts.push(s.strip_prefix('^').unwrap_or(s).to_string());
            } else if let Some(stripped) = s.strip_prefix('^') {
                parts.push(stripped.to_string());
            }
        }
    }
    let joined = parts.concat().trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

fn parse_ink_choice_array(
    knot_id: &str,
    choice_ordinal: usize,
    sub_arr: &[Value],
    parent_arr: &[Value],
    choice_effects: &mut BTreeMap<(String, String), Vec<NarrativeEffect>>,
    choice_responses: &mut BTreeMap<(String, String), String>,
    quests: &mut QuestGraph,
) -> Option<DialogueChoiceSpec> {
    let mut choice_star_target: Option<String> = None;
    let mut required_var: Option<String> = None;
    let mut inline_body: Option<Vec<Value>> = None;

    for item in sub_arr {
        if let Value::Object(obj) = item {
            if let Some(star) = obj.get("*").and_then(|v| v.as_str()) {
                let key = star.strip_prefix(".^.").unwrap_or(star).to_string();
                choice_star_target = Some(key);
            } else if let Some(var_ref) = obj.get("VAR?").and_then(|v| v.as_str()) {
                required_var = Some(var_ref.to_string());
            }
        }
    }

    let choice_key = choice_star_target?;

    // Locate the choice target container `{ "<choice_key>": [...] }` in `sub_arr` or `parent_arr`
    for item in sub_arr.iter().chain(parent_arr.iter()) {
        if let Value::Object(obj) = item {
            if let Some(arr) = obj.get(&choice_key).and_then(|v| v.as_array()) {
                inline_body = Some(arr.clone());
                break;
            }
        }
    }

    let mut next_node: Option<String> = None;
    let mut effects: Vec<NarrativeEffect> = Vec::new();
    let mut resp_parts: Vec<String> = Vec::new();

    if let Some(body_arr) = inline_body {
        let mut stack: Vec<NarrativeValue> = Vec::new();
        for bitem in &body_arr {
            match bitem {
                Value::Bool(b) => stack.push(NarrativeValue::Bool(*b)),
                Value::Number(n) => {
                    if let Some(f) = n.as_f64() {
                        stack.push(NarrativeValue::Number(f as f32));
                    }
                }
                Value::String(s) => {
                    if let Some(qspec) = s.strip_prefix("#quest:") {
                        if let Some((qid, qst)) = parse_quest_tag(qspec) {
                            let _ = quests.add_quest(qid.clone(), qid.clone(), Vec::new(), QuestStatus::Locked);
                            effects.push(NarrativeEffect::SetQuest {
                                quest_id: qid,
                                status: qst,
                            });
                        }
                    } else if let Some(txt) = s.strip_prefix('^') {
                        resp_parts.push(txt.to_string());
                    }
                }
                Value::Object(obj) => {
                    if let Some(target) = obj.get("->").and_then(|v| v.as_str()) {
                        if !target.starts_with('.') && target != "done" && target != "end" {
                            next_node = Some(target.to_string());
                        }
                    } else if let Some(var_name) = obj.get("VAR=").and_then(|v| v.as_str()) {
                        if let Some(val) = stack.pop() {
                            effects.push(NarrativeEffect::SetVar {
                                name: var_name.to_string(),
                                value: val,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let id = if choice_key.is_empty() {
        format!("c-{choice_ordinal}")
    } else {
        choice_key
    };
    let text_key = format!("{knot_id}.choice.{id}");
    if !effects.is_empty() {
        choice_effects.insert((knot_id.to_string(), id.clone()), effects);
    }
    let resp = resp_parts.concat().trim().to_string();
    if !resp.is_empty() {
        choice_responses.insert((knot_id.to_string(), id.clone()), resp);
    }

    Some(DialogueChoiceSpec {
        id,
        text_key,
        next_node,
        required_var: required_var.clone(),
        min_value: if required_var.is_some() { 1.0 } else { 0.0 },
    })
}

/// Pure-Rust Yarn Spinner `.yarn` importer.
pub struct YarnImporter;

impl YarnImporter {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(input: &str) -> Result<ImportedStory, String> {
        let mut tree = DialogueTree::default();
        let mut initial_vars: BTreeMap<String, NarrativeValue> = BTreeMap::new();
        let mut node_effects: BTreeMap<String, Vec<NarrativeEffect>> = BTreeMap::new();
        let mut choice_effects: BTreeMap<(String, String), Vec<NarrativeEffect>> = BTreeMap::new();
        let mut choice_responses: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut node_tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut quests = QuestGraph::default();
        let mut locale = LocaleTable::new("en-US");
        let mut jumps: Vec<(String, String)> = Vec::new();
        let mut node_order: Vec<String> = Vec::new();

        for raw_block in input.split("\n===") {
            let block = raw_block.trim();
            let block = block.strip_suffix("===").unwrap_or(block).trim();
            if block.is_empty() {
                continue;
            }
            let Some((header_part, body_part)) = block.split_once("---") else {
                return Err("invalid .yarn node: missing '---' header separator".to_string());
            };
            let mut title: Option<String> = None;
            let mut tags: Vec<String> = Vec::new();
            for hline in header_part.lines() {
                let hline = hline.trim();
                if hline.is_empty() || hline.starts_with("//") {
                    continue;
                }
                if let Some(t) = hline.strip_prefix("title:") {
                    title = Some(t.trim().to_string());
                } else if let Some(tg) = hline.strip_prefix("tags:") {
                    for part in tg.split(|c: char| c.is_whitespace() || c == ',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            tags.push(p.to_string());
                        }
                    }
                }
            }
            let node_id = title
                .filter(|t| !t.is_empty())
                .ok_or_else(|| "invalid .yarn node: missing 'title:'".to_string())?;
            node_order.push(node_id.clone());

            let mut speaker = String::from("Narrator");
            for t in &tags {
                if let Some(sp) = t.strip_prefix("speaker_") {
                    if !sp.is_empty() {
                        speaker = capitalize_first(sp);
                    }
                } else if let Some(qspec) = t.strip_prefix("quest:") {
                    if let Some((qid, qst)) = parse_quest_tag(qspec) {
                        let _ = quests.add_quest(qid.clone(), qid.clone(), Vec::new(), QuestStatus::Locked);
                        node_effects
                            .entry(node_id.clone())
                            .or_default()
                            .push(NarrativeEffect::SetQuest {
                                quest_id: qid,
                                status: qst,
                            });
                    }
                }
            }

            let mut body_lines: Vec<String> = Vec::new();
            let mut choices: Vec<DialogueChoiceSpec> = Vec::new();
            let mut active_choice: Option<usize> = None;
            let mut active_choice_indent: usize = 0;

            for raw_line in body_part.lines() {
                let indent = raw_line.len() - raw_line.trim_start().len();
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with("//") {
                    continue;
                }

                // Exit indented choice block if indentation returned to base level
                if active_choice.is_some() && indent <= active_choice_indent && !line.starts_with("->") {
                    active_choice = None;
                }

                if let Some(choice_rest) = line.strip_prefix("->") {
                    let (label, required_var, min_value) = parse_yarn_choice_line(choice_rest.trim());
                    let cid = format!("c-{}", choices.len());
                    let tkey = format!("{node_id}.choice.{cid}");
                    locale.insert("en-US", &tkey, &label);
                    choices.push(DialogueChoiceSpec {
                        id: cid,
                        text_key: tkey,
                        next_node: None,
                        required_var,
                        min_value,
                    });
                    active_choice = Some(choices.len() - 1);
                    active_choice_indent = indent;
                    continue;
                }

                if let Some(cmd) = line.strip_prefix("<<").and_then(|s| s.strip_suffix(">>")) {
                    let cmd = cmd.trim();
                    if let Some(decl) = cmd.strip_prefix("declare ") {
                        let (vname, val) = parse_yarn_declare(decl)?;
                        initial_vars.insert(vname, val);
                    } else if let Some(set_expr) = cmd.strip_prefix("set ") {
                        let eff = parse_yarn_set(set_expr)?;
                        if let Some(cidx) = active_choice {
                            let cid = choices[cidx].id.clone();
                            choice_effects
                                .entry((node_id.clone(), cid))
                                .or_default()
                                .push(eff);
                        } else {
                            node_effects.entry(node_id.clone()).or_default().push(eff);
                        }
                    } else if let Some(target) = cmd.strip_prefix("jump ") {
                        let target = target.trim().to_string();
                        if target.is_empty() {
                            return Err(format!("empty <<jump>> target in node '{node_id}'"));
                        }
                        jumps.push((node_id.clone(), target.clone()));
                        if let Some(cidx) = active_choice {
                            choices[cidx].next_node = Some(target);
                        } else if choices.is_empty() {
                            let cid = "continue".to_string();
                            let tkey = format!("{node_id}.choice.{cid}");
                            locale.insert("en-US", &tkey, "Continue");
                            choices.push(DialogueChoiceSpec {
                                id: cid,
                                text_key: tkey,
                                next_node: Some(target),
                                required_var: None,
                                min_value: 0.0,
                            });
                        }
                    }
                    continue;
                }

                if let Some(cidx) = active_choice {
                    let cid = choices[cidx].id.clone();
                    let text_only = if let Some((_sp, msg)) = split_yarn_speaker(line) {
                        msg.to_string()
                    } else {
                        line.to_string()
                    };
                    choice_responses
                        .entry((node_id.clone(), cid))
                        .and_modify(|prev| {
                            prev.push(' ');
                            prev.push_str(&text_only);
                        })
                        .or_insert(text_only);
                } else if let Some((sp, msg)) = split_yarn_speaker(line) {
                    speaker = sp.to_string();
                    body_lines.push(msg.to_string());
                } else {
                    body_lines.push(line.to_string());
                }
            }

            let body = body_lines.join("\n");
            let speaker_key = format!("{node_id}.speaker");
            let body_key = format!("{node_id}.body");
            locale.insert("en-US", &speaker_key, &speaker);
            locale.insert("en-US", &body_key, &body);

            tree.nodes.insert(
                node_id.clone(),
                DialogueNodeSpec {
                    id: node_id.clone(),
                    speaker_key,
                    body_key,
                    choices,
                },
            );
            if !tags.is_empty() {
                node_tags.insert(node_id, tags);
            }
        }

        if tree.nodes.is_empty() {
            return Err("invalid .yarn script: no nodes found".to_string());
        }

        for (from_node, target) in &jumps {
            if !tree.nodes.contains_key(target) {
                return Err(format!(
                    "broken yarn reference: <<jump {target}>> in node '{from_node}' targets missing node"
                ));
            }
        }

        tree.root_node = if tree.nodes.contains_key("Start") {
            "Start".to_string()
        } else if tree.nodes.contains_key("start") {
            "start".to_string()
        } else {
            node_order.into_iter().next().unwrap_or_default()
        };

        let story_title = tree.root_node.clone();
        Ok(ImportedStory {
            story_title,
            dialogue_tree: tree,
            initial_vars,
            node_effects,
            choice_effects,
            choice_responses,
            node_tags,
            quests,
            locale,
        })
    }
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn split_yarn_speaker(line: &str) -> Option<(&str, &str)> {
    let (sp, rest) = line.split_once(':')?;
    let sp = sp.trim();
    if sp.is_empty() || sp.contains(' ') || sp.starts_with('<') || sp.starts_with('"') {
        return None;
    }
    Some((sp, rest.trim()))
}

fn parse_yarn_choice_line(s: &str) -> (String, Option<String>, f32) {
    if let Some(if_idx) = s.find("<<if ") {
        let label = s[..if_idx].trim().to_string();
        if let Some(end_idx) = s[if_idx..].find(">>") {
            let cond = s[if_idx + 5..if_idx + end_idx].trim();
            if let Some((var_part, val_part)) = cond.split_once(">=") {
                let vname = var_part.trim().trim_start_matches('$').to_string();
                let min_v = val_part.trim().parse::<f32>().unwrap_or(1.0);
                return (label, Some(vname), min_v);
            }
            if let Some((var_part, val_part)) = cond.split_once('>') {
                let vname = var_part.trim().trim_start_matches('$').to_string();
                let min_v = val_part.trim().parse::<f32>().unwrap_or(0.0) + 1e-4;
                return (label, Some(vname), min_v);
            }
            let vname = cond.trim_start_matches('$').to_string();
            return (label, Some(vname), 1.0);
        }
    }
    (s.to_string(), None, 0.0)
}

fn parse_yarn_literal(s: &str) -> NarrativeValue {
    let s = s.trim();
    if s.eq_ignore_ascii_case("true") {
        NarrativeValue::Bool(true)
    } else if s.eq_ignore_ascii_case("false") {
        NarrativeValue::Bool(false)
    } else if let Some(inner) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        NarrativeValue::Text(inner.to_string())
    } else if let Ok(num) = s.parse::<f32>() {
        NarrativeValue::Number(num)
    } else {
        NarrativeValue::Text(s.to_string())
    }
}

fn parse_yarn_declare(decl: &str) -> Result<(String, NarrativeValue), String> {
    let (lhs, rhs) = decl
        .split_once('=')
        .ok_or_else(|| format!("malformed yarn <<declare {decl}>>"))?;
    let name = lhs.trim().trim_start_matches('$').to_string();
    if name.is_empty() {
        return Err("empty variable name in <<declare>>".to_string());
    }
    Ok((name, parse_yarn_literal(rhs)))
}

fn parse_yarn_set(expr: &str) -> Result<NarrativeEffect, String> {
    if let Some((lhs, rhs)) = expr.split_once("+=") {
        let name = lhs.trim().trim_start_matches('$').to_string();
        let delta = rhs
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid numeric delta in <<set {expr}>>"))?;
        return Ok(NarrativeEffect::AddVar { name, delta });
    }
    if let Some((lhs, rhs)) = expr.split_once("-=") {
        let name = lhs.trim().trim_start_matches('$').to_string();
        let delta = rhs
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid numeric delta in <<set {expr}>>"))?;
        return Ok(NarrativeEffect::AddVar { name, delta: -delta });
    }
    let (lhs, rhs) = expr
        .split_once('=')
        .ok_or_else(|| format!("malformed yarn <<set {expr}>>"))?;
    let name = lhs.trim().trim_start_matches('$').to_string();
    let rhs = rhs.trim();
    let var_tok = format!("${name}");
    if let Some(after) = rhs.strip_prefix(&var_tok) {
        let after = after.trim();
        if let Some(num_s) = after.strip_prefix('+') {
            let delta = num_s
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid delta in <<set {expr}>>"))?;
            return Ok(NarrativeEffect::AddVar { name, delta });
        }
        if let Some(num_s) = after.strip_prefix('-') {
            let delta = num_s
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid delta in <<set {expr}>>"))?;
            return Ok(NarrativeEffect::AddVar { name, delta: -delta });
        }
    }
    Ok(NarrativeEffect::SetVar {
        name,
        value: parse_yarn_literal(rhs),
    })
}

/// Deterministic runtime stepping through a [`DialogueTree`] with variable & quest effects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DialogueRunner {
    pub story_title: String,
    pub tree: DialogueTree,
    pub current_node: Option<String>,
    pub vars: BTreeMap<String, NarrativeValue>,
    pub history: Vec<String>,
    pub last_response: Option<String>,
    pub completed: bool,
    #[serde(default)]
    pub node_effects: BTreeMap<String, Vec<NarrativeEffect>>,
    #[serde(default)]
    pub choice_effects: BTreeMap<String, Vec<NarrativeEffect>>,
    #[serde(default)]
    pub choice_responses: BTreeMap<String, String>,
    #[serde(default)]
    pub node_tags: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub pending_quest_updates: Vec<(String, QuestStatus)>,
}

impl DialogueRunner {
    pub fn from_imported(story: &ImportedStory) -> Self {
        let choice_effects = story
            .choice_effects
            .iter()
            .map(|((n, c), effs)| (format!("{n}::{c}"), effs.clone()))
            .collect();
        let choice_responses = story
            .choice_responses
            .iter()
            .map(|((n, c), resp)| (format!("{n}::{c}"), resp.clone()))
            .collect();
        Self {
            story_title: story.story_title.clone(),
            tree: story.dialogue_tree.clone(),
            current_node: None,
            vars: story.initial_vars.clone(),
            history: Vec::new(),
            last_response: None,
            completed: false,
            node_effects: story.node_effects.clone(),
            choice_effects,
            choice_responses,
            node_tags: story.node_tags.clone(),
            pending_quest_updates: Vec::new(),
        }
    }

    pub fn from_tree(tree: DialogueTree) -> Self {
        Self {
            story_title: tree.root_node.clone(),
            tree,
            ..Default::default()
        }
    }

    pub fn f32_vars(&self) -> HashMap<String, f32> {
        self.vars
            .iter()
            .map(|(k, v)| (k.clone(), v.as_f32()))
            .collect()
    }

    pub fn set_var(&mut self, name: impl Into<String>, value: NarrativeValue) {
        self.vars.insert(name.into(), value);
    }

    pub fn take_quest_updates(&mut self) -> Vec<(String, QuestStatus)> {
        std::mem::take(&mut self.pending_quest_updates)
    }

    fn apply_effects(&mut self, effs: &[NarrativeEffect]) {
        for eff in effs {
            match eff {
                NarrativeEffect::SetVar { name, value } => {
                    self.vars.insert(name.clone(), value.clone());
                }
                NarrativeEffect::AddVar { name, delta } => {
                    let cur = self.vars.get(name).map_or(0.0, NarrativeValue::as_f32);
                    self.vars
                        .insert(name.clone(), NarrativeValue::Number(cur + delta));
                }
                NarrativeEffect::SetQuest { quest_id, status } => {
                    self.pending_quest_updates
                        .push((quest_id.clone(), *status));
                }
            }
        }
    }

    pub fn start(&mut self, knot_opt: Option<&str>) -> Result<DialogueStepSnapshot, String> {
        let target = match knot_opt.map(str::trim).filter(|s| !s.is_empty()) {
            Some(k) => k.to_string(),
            None => self.tree.root_node.clone(),
        };
        if target.is_empty() || !self.tree.nodes.contains_key(&target) {
            return Err(format!("unknown dialogue knot/node '{target}'"));
        }
        self.current_node = Some(target.clone());
        self.history.clear();
        self.history.push(target.clone());
        self.last_response = None;
        self.completed = false;
        self.pending_quest_updates.clear();

        if let Some(effs) = self.node_effects.get(&target).cloned() {
            self.apply_effects(&effs);
        }
        let avail = self.tree.available_choices(&target, &self.f32_vars());
        if avail.is_empty() {
            self.completed = true;
        }
        Ok(self.current_state())
    }

    /// Select choice `index`. Negative or out-of-range indices return `Err` with zero state mutation.
    pub fn choose(&mut self, index: isize) -> Result<DialogueStepSnapshot, String> {
        if index < 0 {
            return Err(format!("invalid negative choice index {index}"));
        }
        let Some(cur_id) = self.current_node.clone() else {
            return Err("dialogue runner has not started".to_string());
        };
        if self.completed {
            return Err("dialogue has already completed".to_string());
        }
        let vars_f32 = self.f32_vars();
        let available = self.tree.available_choices(&cur_id, &vars_f32);
        let idx_u = index as usize;
        if idx_u >= available.len() {
            return Err(format!(
                "choice index {index} out of range (available: {})",
                available.len()
            ));
        }
        let chosen_id = available[idx_u].id.clone();
        let next_node = available[idx_u].next_node.clone();

        if let Some(ref target) = next_node {
            if !self.tree.nodes.contains_key(target) {
                return Err(format!(
                    "broken dialogue target '{target}' from '{cur_id}' choice '{chosen_id}'"
                ));
            }
        }

        // All validation passed — apply mutations atomically.
        let ckey = format!("{cur_id}::{chosen_id}");
        if let Some(effs) = self.choice_effects.get(&ckey).cloned() {
            self.apply_effects(&effs);
        }
        self.last_response = self.choice_responses.get(&ckey).cloned();

        if let Some(target) = next_node {
            self.current_node = Some(target.clone());
            self.history.push(target.clone());
            if let Some(effs) = self.node_effects.get(&target).cloned() {
                self.apply_effects(&effs);
            }
            let next_avail = self.tree.available_choices(&target, &self.f32_vars());
            self.completed = next_avail.is_empty();
        } else {
            self.completed = true;
        }

        Ok(self.current_state())
    }

    pub fn current_state(&self) -> DialogueStepSnapshot {
        self.current_state_resolved(&LocaleTable::default(), &QuestGraph::default())
    }

    pub fn current_state_resolved(
        &self,
        locale: &LocaleTable,
        quests: &QuestGraph,
    ) -> DialogueStepSnapshot {
        let mut speaker = String::new();
        let mut text = String::new();
        let mut choices_out = Vec::new();
        let mut tags = Vec::new();

        if let Some(cur_id) = &self.current_node {
            if let Some(node) = self.tree.nodes.get(cur_id) {
                speaker = locale.translate(&node.speaker_key).to_string();
                text = locale.translate(&node.body_key).to_string();
                let vars_f32 = self.f32_vars();
                for (i, ch) in self.tree.available_choices(cur_id, &vars_f32).into_iter().enumerate() {
                    choices_out.push(DialogueChoiceSnapshot {
                        index: i,
                        id: ch.id.clone(),
                        text: locale.translate(&ch.text_key).to_string(),
                        next_node: ch.next_node.clone(),
                    });
                }
            }
            if let Some(t) = self.node_tags.get(cur_id) {
                tags = t.clone();
            }
        }
        let quest_map: BTreeMap<String, QuestStatus> = quests
            .quests
            .iter()
            .map(|(k, v)| (k.clone(), v.status))
            .collect();

        DialogueStepSnapshot {
            ok: true,
            story_title: self.story_title.clone(),
            current_node: self.current_node.clone(),
            speaker,
            text,
            response_text: self.last_response.clone(),
            choices: choices_out,
            vars: self.vars.clone(),
            quests: quest_map,
            tags,
            completed: self.completed,
            history: self.history.clone(),
        }
    }
}

/// Canonical narrative state persisted inside [`crate::world_doc::UnifiedScene`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NarrativeState {
    pub story_title: String,
    pub dialogue_tree: DialogueTree,
    pub runner: DialogueRunner,
    pub quests: QuestGraph,
    pub locale: LocaleTable,
}

impl NarrativeState {
    pub fn is_empty(&self) -> bool {
        self.story_title.is_empty()
            && self.dialogue_tree.nodes.is_empty()
            && self.dialogue_tree.root_node.is_empty()
            && self.runner.current_node.is_none()
            && self.runner.vars.is_empty()
            && self.runner.history.is_empty()
            && self.quests.is_empty()
            && self.locale.locales().is_empty()
    }

    fn flush_runner_quests(&mut self) {
        for (qid, status) in self.runner.take_quest_updates() {
            if self.quests.quests.contains_key(&qid) {
                let _ = self.quests.advance(&qid, status);
            } else {
                let _ = self.quests.add_quest(qid.clone(), qid, Vec::new(), status);
            }
        }
    }

    pub fn load_imported(
        &mut self,
        imported: ImportedStory,
        start_knot: Option<&str>,
    ) -> Result<DialogueStepSnapshot, String> {
        let mut runner = DialogueRunner::from_imported(&imported);
        let _ = runner.start(start_knot)?;
        self.story_title = imported.story_title;
        self.dialogue_tree = imported.dialogue_tree;
        self.runner = runner;
        self.quests = imported.quests;
        self.locale = imported.locale;
        self.flush_runner_quests();
        Ok(self.current_state())
    }

    pub fn load_ink_str(
        &mut self,
        json: &str,
        start_knot: Option<&str>,
    ) -> Result<DialogueStepSnapshot, String> {
        let imported = InkImporter::from_json_str(json)?;
        self.load_imported(imported, start_knot)
    }

    pub fn load_yarn_str(
        &mut self,
        yarn: &str,
        start_node: Option<&str>,
    ) -> Result<DialogueStepSnapshot, String> {
        let imported = YarnImporter::from_str(yarn)?;
        self.load_imported(imported, start_node)
    }

    pub fn choose(&mut self, index: isize) -> Result<DialogueStepSnapshot, String> {
        crate::profile_scope!("NarrativeState::choose", "narrative");
        let _ = self.runner.choose(index)?;
        self.flush_runner_quests();
        Ok(self.current_state())
    }

    pub fn current_state(&self) -> DialogueStepSnapshot {
        self.runner
            .current_state_resolved(&self.locale, &self.quests)
    }

    pub fn advance_quest(&mut self, quest_id: &str, status: QuestStatus) -> Result<(), String> {
        crate::profile_scope!("NarrativeState::advance_quest", "narrative");
        self.quests.advance(quest_id, status)
    }

    pub fn add_quest_edge(&mut self, from: &str, to: &str) -> Result<(), String> {
        self.quests.add_edge(from, to)
    }

    /// Deterministic 64-bit FNV-1a digest over all sorted narrative, quest, variable, and locale state.
    pub fn deterministic_hash(&self) -> u64 {
        crate::profile_scope!("NarrativeState::deterministic_hash", "narrative");
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        fnv_mix(&mut h, b"title:");
        fnv_mix(&mut h, self.story_title.as_bytes());
        fnv_mix(&mut h, b"|root:");
        fnv_mix(&mut h, self.dialogue_tree.root_node.as_bytes());

        let mut node_keys: Vec<&String> = self.dialogue_tree.nodes.keys().collect();
        node_keys.sort();
        for nk in node_keys {
            if let Some(n) = self.dialogue_tree.nodes.get(nk) {
                fnv_mix(&mut h, b"|n:");
                fnv_mix(&mut h, n.id.as_bytes());
                fnv_mix(&mut h, b":");
                fnv_mix(&mut h, n.speaker_key.as_bytes());
                fnv_mix(&mut h, b":");
                fnv_mix(&mut h, n.body_key.as_bytes());
                for ch in &n.choices {
                    fnv_mix(&mut h, b"|c:");
                    fnv_mix(&mut h, ch.id.as_bytes());
                    fnv_mix(&mut h, b":");
                    fnv_mix(&mut h, ch.text_key.as_bytes());
                    if let Some(nn) = &ch.next_node {
                        fnv_mix(&mut h, b"->");
                        fnv_mix(&mut h, nn.as_bytes());
                    }
                }
            }
        }

        if let Some(cur) = &self.runner.current_node {
            fnv_mix(&mut h, b"|cur:");
            fnv_mix(&mut h, cur.as_bytes());
        }
        fnv_mix(&mut h, &[u8::from(self.runner.completed)]);
        for (vk, vv) in &self.runner.vars {
            fnv_mix(&mut h, b"|v:");
            fnv_mix(&mut h, vk.as_bytes());
            fnv_mix(&mut h, b"=");
            fnv_mix(&mut h, vv.as_text().as_bytes());
        }
        for step in &self.runner.history {
            fnv_mix(&mut h, b"|h:");
            fnv_mix(&mut h, step.as_bytes());
        }
        fnv_mix(&mut h, &self.quests.deterministic_hash().to_le_bytes());

        fnv_mix(&mut h, b"|loc_cur:");
        fnv_mix(&mut h, self.locale.current_locale().as_bytes());
        for loc in self.locale.locales() {
            if let Some(entries) = self.locale.entries_for(&loc) {
                let mut ekeys: Vec<&String> = entries.keys().collect();
                ekeys.sort();
                for ek in ekeys {
                    if let Some(ev) = entries.get(ek) {
                        fnv_mix(&mut h, b"|l:");
                        fnv_mix(&mut h, loc.as_bytes());
                        fnv_mix(&mut h, b":");
                        fnv_mix(&mut h, ek.as_bytes());
                        fnv_mix(&mut h, b"=");
                        fnv_mix(&mut h, ev.as_bytes());
                    }
                }
            }
        }
        h
    }

    pub fn to_canonical_compact_json(&self) -> Result<String, String> {
        let val = serde_json::to_value(self)
            .map_err(|e| format!("failed to serialize NarrativeState: {e}"))?;
        let sorted = sort_json_keys(val);
        serde_json::to_string(&sorted)
            .map_err(|e| format!("failed to format NarrativeState JSON: {e}"))
    }

    pub fn from_json_str(s: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(s)
            .map_err(|e| format!("failed to deserialize NarrativeState: {e}"))
    }
}

fn sort_json_keys(val: Value) -> Value {
    match val {
        Value::Object(map) => {
            let sorted: BTreeMap<String, Value> = map
                .into_iter()
                .map(|(k, v)| (k, sort_json_keys(v)))
                .collect();
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(sort_json_keys).collect()),
        other => other,
    }
}

fn fnv_mix(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ink_json() -> &'static str {
        r##"{
          "inkVersion": 21,
          "root": [
            [
              "^Welcome to ",
              {"^->": "start"},
              "\n",
              "done"
            ],
            "done",
            {
              "start": [
                "#speaker:Quartermaster",
                "#quest:q_intro:active",
                "^The vault gate is sealed. Will you inspect the relay or forge the key?",
                "\n",
                ["ev", "str", "^Inspect relay", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "inspect_relay"}, {"#f": 5}]}],
                ["ev", "str", "^Forge key", "/str", "/ev", {"*": ".^.c-1", "flg": 20}, {"c-1": ["\n", {"->": "forge_key"}, {"#f": 5}]}],
                {"#f": 5}
              ],
              "inspect_relay": [
                "#speaker:Quartermaster",
                "#quest:q_intro:completed",
                "ev", true, "/ev", {"VAR=": "quest_started", "re": true},
                "^Relay power restored.",
                "\n",
                "done"
              ],
              "forge_key": [
                "#speaker:Quartermaster",
                "#quest:q_intro:completed",
                "^Key forged at the foundry.",
                "\n",
                "done"
              ],
              "global decl": [
                "ev", false, {"VAR=": "quest_started"}, "str", "^VaultGate", "/str", {"VAR=": "story_title"}, "/ev", "end", null
              ]
            }
          ],
          "listDefs": {}
        }"##
    }

    fn sample_yarn_script() -> &'static str {
        r#"title: Start
tags: quest_intro speaker_quartermaster
---
<<declare $reputation = 0>>
Quartermaster: The outpost shields are offline.
-> Restore power at the relay
    <<set $reputation = $reputation + 1>>
    Quartermaster: Power is back online.
    <<jump RelayOnline>>
-> Request salvage supplies
    Quartermaster: Take these alloy plates.
===
title: RelayOnline
tags: quest_complete
---
Quartermaster: Gate unlocked. Safe travels.
===
"#
    }

    #[test]
    fn ink_importer_and_runner_branching_and_quests() {
        let mut state = NarrativeState::default();
        assert!(state.is_empty());

        let snap0 = state.load_ink_str(sample_ink_json(), Some("start")).unwrap();
        assert!(!state.is_empty());
        assert_eq!(state.story_title, "VaultGate");
        assert_eq!(snap0.current_node.as_deref(), Some("start"));
        assert_eq!(snap0.speaker, "Quartermaster");
        assert!(snap0.text.contains("vault gate is sealed"));
        assert_eq!(snap0.choices.len(), 2);
        assert_eq!(snap0.choices[0].text, "Inspect relay");
        assert_eq!(snap0.quests.get("q_intro"), Some(&QuestStatus::Active));

        // Out-of-range and negative choice indices reject cleanly with ZERO state mutation
        let hash_before = state.deterministic_hash();
        assert!(state.choose(-1).is_err());
        assert!(state.choose(99).is_err());
        assert_eq!(state.deterministic_hash(), hash_before);
        assert_eq!(state.current_state().current_node.as_deref(), Some("start"));

        let snap1 = state.choose(0).unwrap();
        assert_eq!(snap1.current_node.as_deref(), Some("inspect_relay"));
        assert!(snap1.text.contains("Relay power restored"));
        assert_eq!(
            snap1.vars.get("quest_started"),
            Some(&NarrativeValue::Bool(true))
        );
        assert_eq!(snap1.quests.get("q_intro"), Some(&QuestStatus::Completed));
        assert!(snap1.completed);
    }

    #[test]
    fn ink_importer_rejects_malformed_json_and_missing_root() {
        assert!(InkImporter::from_json_str("{not valid json").is_err());
        assert!(InkImporter::from_json_str(r#"{"inkVersion": 21}"#).is_err());
        assert!(InkImporter::from_json_str(r#"{"root": []}"#).is_err());
    }

    #[test]
    fn yarn_importer_executes_vars_and_jumps_and_rejects_broken_jumps() {
        let mut state = NarrativeState::default();
        let snap0 = state.load_yarn_str(sample_yarn_script(), Some("Start")).unwrap();
        assert_eq!(snap0.speaker, "Quartermaster");
        assert!(snap0.text.contains("outpost shields are offline"));
        assert_eq!(
            snap0.vars.get("reputation"),
            Some(&NarrativeValue::Number(0.0))
        );

        let snap1 = state.choose(0).unwrap();
        assert_eq!(snap1.current_node.as_deref(), Some("RelayOnline"));
        assert!(snap1.text.contains("Gate unlocked"));
        assert_eq!(
            snap1.vars.get("reputation"),
            Some(&NarrativeValue::Number(1.0))
        );

        let broken = "title: Start\n---\nQuartermaster: Hello\n-> Bad jump\n    <<jump MissingKnot>>\n===\n";
        let err = YarnImporter::from_str(broken).unwrap_err();
        assert!(err.contains("MissingKnot"));
    }

    #[test]
    fn quest_graph_cycle_detection_progression_and_deterministic_hash() {
        let mut g1 = QuestGraph::default();
        g1.add_quest("q_intro", "Intro", vec!["reach_relay".into()], QuestStatus::Active)
            .unwrap();
        g1.add_quest("q_vault", "Vault", vec!["open_vault".into()], QuestStatus::Locked)
            .unwrap();
        g1.add_edge("q_intro", "q_vault").unwrap();

        // Self-loop and multi-hop cycle rejected
        assert!(g1.add_edge("q_cycle", "q_cycle").is_err());
        g1.add_quest("q_final", "Final", vec![], QuestStatus::Locked)
            .unwrap();
        g1.add_edge("q_vault", "q_final").unwrap();
        assert!(g1.add_edge("q_final", "q_intro").is_err());

        // Unknown quest and unmet prerequisites rejected
        assert!(g1.advance("nonexistent", QuestStatus::Completed).is_err());
        assert!(g1.advance("q_vault", QuestStatus::Active).is_err());

        // Completing q_intro unlocks q_vault automatically
        g1.advance("q_intro", QuestStatus::Completed).unwrap();
        assert_eq!(g1.quests["q_vault"].status, QuestStatus::Active);

        // Deterministic hash invariant across identical graphs constructed independently
        let mut g2 = QuestGraph::default();
        g2.add_quest("q_final", "Final", vec![], QuestStatus::Locked)
            .unwrap();
        g2.add_quest("q_vault", "Vault", vec!["open_vault".into()], QuestStatus::Locked)
            .unwrap();
        g2.add_quest("q_intro", "Intro", vec!["reach_relay".into()], QuestStatus::Active)
            .unwrap();
        g2.add_edge("q_intro", "q_vault").unwrap();
        g2.add_edge("q_vault", "q_final").unwrap();
        g2.advance("q_intro", QuestStatus::Completed).unwrap();
        assert_eq!(g1.deterministic_hash(), g2.deterministic_hash());
    }

    #[test]
    fn quest_graph_enforces_transition_matrix_and_prereqs_across_all_states() {
        let mut g = QuestGraph::default();
        g.add_quest("A", "Quest A", vec![], QuestStatus::Active).unwrap();
        g.add_quest("B", "Quest B", vec![], QuestStatus::Locked).unwrap();
        g.add_edge("A", "B").unwrap();

        // BUG-M3-01: Locked -> Failed must be rejected, and Failed -> Completed cannot bypass prereqs
        assert!(g.advance("B", QuestStatus::Failed).is_err());
        assert_eq!(g.quests["B"].status, QuestStatus::Locked);
        assert!(g.advance("B", QuestStatus::Active).is_err());
        assert!(g.advance("B", QuestStatus::Completed).is_err());

        // Active -> Locked must be rejected
        assert!(g.advance("A", QuestStatus::Locked).is_err());
        assert_eq!(g.quests["A"].status, QuestStatus::Active);

        // Idempotent same-state transitions remain valid
        g.advance("A", QuestStatus::Active).unwrap();
        g.advance("B", QuestStatus::Locked).unwrap();

        // Complete A -> unlocks B to Active; idempotent Completed -> Completed succeeds
        g.advance("A", QuestStatus::Completed).unwrap();
        assert_eq!(g.quests["A"].status, QuestStatus::Completed);
        assert_eq!(g.quests["B"].status, QuestStatus::Active);
        g.advance("A", QuestStatus::Completed).unwrap();

        // BUG-M3-02: Terminal state Completed cannot regress to Locked, Active, or Failed
        assert!(g.advance("A", QuestStatus::Locked).is_err());
        assert!(g.advance("A", QuestStatus::Active).is_err());
        assert!(g.advance("A", QuestStatus::Failed).is_err());
        assert_eq!(g.quests["A"].status, QuestStatus::Completed);

        // Active -> Failed is valid, then terminal state Failed cannot transition to other states
        g.advance("B", QuestStatus::Failed).unwrap();
        assert_eq!(g.quests["B"].status, QuestStatus::Failed);
        g.advance("B", QuestStatus::Failed).unwrap();
        assert!(g.advance("B", QuestStatus::Completed).is_err());
        assert!(g.advance("B", QuestStatus::Active).is_err());
        assert!(g.advance("B", QuestStatus::Locked).is_err());
        assert_eq!(g.quests["B"].status, QuestStatus::Failed);
    }
}
