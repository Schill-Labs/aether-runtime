//! The complete editor command surface: the headless core ([`aether_editor`]) plus the commands
//! that need files, content or the renderer. Studio's command palette and the agent tools
//! (`ed_<name>`) both run commands through [`execute`].

use crate::content::{self, ContentEntry, ContentKind};
use crate::unified_bridge::UnifiedBridge;
use aether_core::world_doc::{EntityId, MaterialId};
use aether_editor::{CommandKind, CommandSpec, Param, ParamKind};
use aether_render::Renderer;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const TOOL_PREFIX: &str = "ed_";

const fn opt(name: &'static str, kind: ParamKind, doc: &'static str) -> Param {
    Param {
        name,
        kind,
        required: false,
        doc,
    }
}

const fn req(name: &'static str, kind: ParamKind, doc: &'static str) -> Param {
    Param {
        name,
        kind,
        required: true,
        doc,
    }
}

const fn cmd(
    name: &'static str,
    title: &'static str,
    category: &'static str,
    kind: CommandKind,
    doc: &'static str,
    params: &'static [Param],
) -> CommandSpec {
    CommandSpec {
        name,
        title,
        category,
        doc,
        kind,
        params,
    }
}

const KINDS: ParamKind = ParamKind::Enum(&["mesh", "texture", "environment"]);

/// Commands that need more than the scene. Undo for the scene-editing ones is the shared history;
/// file operations (open, save, import) are not undo entries.
pub const HOST_COMMANDS: &[CommandSpec] = &[
    cmd(
        "scene_new",
        "New scene",
        "File",
        CommandKind::Session,
        "Replace the scene with an empty one. Fails on unsaved changes unless `discard`.",
        &[opt("discard", ParamKind::Bool, "Throw away unsaved changes")],
    ),
    cmd(
        "scene_open",
        "Open scene",
        "File",
        CommandKind::Session,
        "Open a .aether scene and load the content it refers to.",
        &[
            req("path", ParamKind::Text, "Scene file"),
            opt("discard", ParamKind::Bool, "Throw away unsaved changes"),
        ],
    ),
    cmd(
        "scene_save",
        "Save scene",
        "File",
        CommandKind::Session,
        "Save the scene. Scenes using project content must be saved inside the project folder.",
        &[opt("path", ParamKind::Text, "Scene file; defaults to the open one")],
    ),
    cmd(
        "project_open",
        "Open project",
        "Content",
        CommandKind::Session,
        "Use a folder as the project; imports go to its Content directory.",
        &[req("path", ParamKind::Text, "Project folder")],
    ),
    cmd(
        "asset_import",
        "Import asset",
        "Content",
        CommandKind::Session,
        "Import glTF, FBX, OBJ, PNG, JPG, HDR or EXR into the project. Importing a known source reimports it.",
        &[req("source", ParamKind::Text, "File to import")],
    ),
    cmd(
        "asset_search",
        "Find asset",
        "Content",
        CommandKind::Query,
        "Search the content library; also lists assets whose source changed.",
        &[
            opt("query", ParamKind::Text, "Words that must all match"),
            opt("kind", KINDS, "Asset kind"),
        ],
    ),
    cmd(
        "asset_reimport",
        "Reimport changed assets",
        "Content",
        CommandKind::Session,
        "Reimport one asset, or every asset whose source file changed.",
        &[opt("asset", ParamKind::Text, "Asset id or name")],
    ),
    cmd(
        "asset_place",
        "Place asset",
        "Content",
        CommandKind::Edit,
        "Place a mesh asset into the scene.",
        &[
            req("asset", ParamKind::Text, "Asset id or name"),
            opt("position", ParamKind::Vec3, "World position in metres"),
            opt("scale", ParamKind::Number, "Uniform scale (default 1)"),
        ],
    ),
    cmd(
        "asset_texture",
        "Assign texture",
        "Material",
        CommandKind::Edit,
        "Put a texture asset into a material slot, or clear the slot.",
        &[
            req("material", ParamKind::Integer, "Material id"),
            req("slot", ParamKind::Enum(content::TEXTURE_SLOTS), "Slot"),
            opt("asset", ParamKind::Text, "Texture asset; omit to clear"),
        ],
    ),
    cmd(
        "asset_environment",
        "Set environment",
        "World",
        CommandKind::Edit,
        "Use an imported HDR or EXR as the sky environment, or clear it.",
        &[opt("asset", ParamKind::Text, "Environment asset; omit to clear")],
    ),
    cmd(
        "game_export",
        "Export game package",
        "File",
        CommandKind::Session,
        "Cook the scene with its meshes, textures and sky into game.apak, unencrypted, in a folder.",
        &[req("folder", ParamKind::Text, "Output folder")],
    ),
    cmd(
        "commands",
        "List commands",
        "Query",
        CommandKind::Query,
        "Every editor command with its arguments.",
        &[],
    ),
];

/// Every editor command: headless core first, then the host commands.
pub fn all() -> impl Iterator<Item = &'static CommandSpec> {
    aether_editor::registry().iter().chain(HOST_COMMANDS)
}

pub fn find(name: &str) -> Option<&'static CommandSpec> {
    all().find(|c| c.name == name)
}

fn kind_name(kind: ParamKind) -> String {
    match kind {
        ParamKind::Id => "entity id".into(),
        ParamKind::Ids => "entity ids".into(),
        ParamKind::Number => "number".into(),
        ParamKind::Integer => "integer".into(),
        ParamKind::Vec3 => "[x,y,z]".into(),
        ParamKind::Vec4 => "[r,g,b,a]".into(),
        ParamKind::Bool => "true|false".into(),
        ParamKind::Text => "text".into(),
        ParamKind::Enum(o) => o.join("|"),
        ParamKind::Array => "list".into(),
        ParamKind::Any => "value".into(),
    }
}

/// JSON schema of a command's arguments.
pub fn args_schema(spec: &CommandSpec) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for p in spec.params {
        let mut s = match p.kind {
            ParamKind::Id => json!({"type": "integer", "minimum": 0}),
            ParamKind::Ids => json!({"type": "array", "items": {"type": "integer", "minimum": 0}}),
            ParamKind::Number => json!({"type": "number"}),
            ParamKind::Integer => json!({"type": "integer"}),
            ParamKind::Vec3 => {
                json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3})
            }
            ParamKind::Vec4 => {
                json!({"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4})
            }
            ParamKind::Bool => json!({"type": "boolean"}),
            ParamKind::Text => json!({"type": "string"}),
            ParamKind::Enum(o) => json!({"type": "string", "enum": o}),
            ParamKind::Array => json!({"type": "array"}),
            ParamKind::Any => json!({}),
        };
        s["description"] = json!(p.doc);
        properties.insert(p.name.to_string(), s);
        if p.required {
            required.push(p.name);
        }
    }
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn entry_json(e: &ContentEntry) -> Value {
    json!({
        "id": e.id,
        "name": e.name,
        "kind": e.kind.as_str(),
        "parts": e.parts.len(),
        "triangles": e.triangles,
        "images": e.images,
        "width": e.width,
        "height": e.height,
        "revision": e.revision,
        "notes": e.notes,
    })
}

/// The argument of each host command that names a file or folder.
const PATH_ARGUMENTS: [(&str, &str); 5] = [
    ("scene_open", "path"),
    ("scene_save", "path"),
    ("project_open", "path"),
    ("asset_import", "source"),
    ("game_export", "folder"),
];

/// `args` with a caller's paths confined to the project root. Commands a person gives through the
/// editor's own interface skip this.
pub(crate) fn confine_paths(name: &str, args: &Value) -> Result<Value, String> {
    let mut args = args.clone();
    for (command, field) in PATH_ARGUMENTS {
        if command != name {
            continue;
        }
        if let Some(raw) = text(&args, field).map(str::to_string) {
            let tool = format!("{TOOL_PREFIX}{name}");
            let path = crate::agent_eyes::confine_to_project(&raw, field, &tool)?;
            args[field] = json!(path);
        }
    }
    Ok(args)
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

/// Look an asset up and make sure its data is loaded.
fn entry(bridge: &mut UnifiedBridge, what: &str) -> Result<ContentEntry, String> {
    let id = bridge.content.resolve(what)?;
    let mut library = std::mem::take(&mut bridge.content);
    let loaded = library.ensure_loaded(bridge, &id);
    bridge.content = library;
    loaded?;
    bridge
        .content
        .get(&id)
        .cloned()
        .ok_or_else(|| format!("no asset '{what}'"))
}

/// Import on this thread through the bridge's library.
pub fn import(bridge: &mut UnifiedBridge, source: &Path) -> Result<ContentEntry, String> {
    let mut library = std::mem::take(&mut bridge.content);
    let result = library.import_now(bridge, source);
    bridge.content = library;
    result
}

/// Upload a prepared background import and record it.
pub fn commit_import(
    bridge: &mut UnifiedBridge,
    prepared: content::Prepared,
) -> Result<ContentEntry, String> {
    let mut library = std::mem::take(&mut bridge.content);
    let result = library.commit(bridge, prepared);
    bridge.content = library;
    result
}

pub fn save_scene(bridge: &mut UnifiedBridge, path: Option<&Path>) -> Result<Value, String> {
    let path: PathBuf = match path {
        Some(p) => p.to_path_buf(),
        None => bridge
            .scene_path
            .clone()
            .ok_or("the scene has never been saved; give a path")?,
    };
    let path = std::path::absolute(&path).map_err(|e| e.to_string())?;
    if !content::ContentLibrary::referenced_ids(&bridge.scene).is_empty() {
        let root = bridge
            .content
            .root()
            .ok_or("the scene uses project content but no project is open")?;
        let root = std::path::absolute(root).map_err(|e| e.to_string())?;
        if !path.starts_with(&root) {
            return Err(format!(
                "save the scene inside the project folder {} so its content can be found again",
                root.display()
            ));
        }
    }
    let out = bridge.save_aether_file(&path)?;
    bridge.scene_path = Some(path);
    bridge.editor.mark_saved();
    Ok(out)
}

/// Whether the scene may be replaced: no open transaction, and edits made by other tools count
/// as unsaved work too.
fn guard_replace(bridge: &mut UnifiedBridge, args: &Value) -> Result<(), String> {
    if bridge.scene.active_tx_depth() > 0 {
        return Err("a scene transaction is open; commit or roll it back first".into());
    }
    bridge.editor.absorb_external(&bridge.scene, "agent edit");
    if bridge.editor.is_dirty() && args["discard"].as_bool() != Some(true) {
        return Err("there are unsaved changes; save first or pass discard=true".into());
    }
    Ok(())
}

fn run_host(
    bridge: &mut UnifiedBridge,
    renderer: &mut Renderer,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "scene_new" => {
            guard_replace(bridge, args)?;
            bridge.reset_to_empty(renderer);
            bridge.scene_path = None;
            bridge.editor.track_external(&bridge.scene);
            Ok(json!({"entities": bridge.scene.len()}))
        }
        "scene_open" => {
            guard_replace(bridge, args)?;
            let path = PathBuf::from(text(args, "path").unwrap_or_default());
            let out = bridge.load_aether_file(&path, renderer)?;
            bridge.scene_path = Some(std::path::absolute(&path).map_err(|e| e.to_string())?);
            bridge.editor.track_external(&bridge.scene);
            Ok(out)
        }
        "scene_save" => save_scene(bridge, text(args, "path").map(Path::new)),
        "project_open" => {
            let path = PathBuf::from(text(args, "path").unwrap_or_default());
            std::fs::create_dir_all(&path)
                .map_err(|e| format!("create {}: {e}", path.display()))?;
            bridge.content.open(&path)?;
            let missing = bridge.content_reload();
            Ok(json!({"assets": bridge.content.len(), "missing": missing.len()}))
        }
        "asset_import" => {
            let e = import(bridge, Path::new(text(args, "source").unwrap_or_default()))?;
            Ok(entry_json(&e))
        }
        "asset_search" => {
            let kind = match text(args, "kind") {
                Some("mesh") => Some(ContentKind::Mesh),
                Some("texture") => Some(ContentKind::Texture),
                Some("environment") => Some(ContentKind::Environment),
                _ => None,
            };
            let found: Vec<Value> = bridge
                .content
                .search(text(args, "query").unwrap_or(""), kind)
                .into_iter()
                .map(entry_json)
                .collect();
            Ok(json!({"assets": found, "stale": bridge.content.stale()}))
        }
        "asset_reimport" => {
            let ids = match text(args, "asset") {
                Some(a) => vec![bridge.content.resolve(a)?],
                None => bridge.content.stale(),
            };
            let mut done = Vec::new();
            for id in ids {
                let source = bridge
                    .content
                    .get(&id)
                    .map(|e| PathBuf::from(&e.source))
                    .ok_or_else(|| format!("no asset '{id}'"))?;
                done.push(entry_json(&import(bridge, &source)?));
            }
            Ok(json!({"reimported": done}))
        }
        "asset_place" => {
            let e = entry(bridge, text(args, "asset").unwrap_or_default())?;
            let position = args
                .get("position")
                .filter(|v| !v.is_null())
                .map(|v| serde_json::from_value::<[f32; 3]>(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or([0.0; 3]);
            let scale = args["scale"].as_f64().unwrap_or(1.0) as f32;
            let id = content::place(&mut bridge.editor, &mut bridge.scene, &e, position, scale)?;
            Ok(json!({"id": id.0}))
        }
        "asset_texture" => {
            let e = match text(args, "asset") {
                Some(a) => Some(entry(bridge, a)?),
                None => None,
            };
            let material = MaterialId(args["material"].as_u64().unwrap_or(0));
            content::assign_texture(
                &mut bridge.editor,
                &mut bridge.scene,
                material,
                text(args, "slot").unwrap_or_default(),
                e.as_ref(),
            )?;
            Ok(json!({"material": material.0}))
        }
        "asset_environment" => {
            let e = match text(args, "asset") {
                Some(a) => Some(entry(bridge, a)?),
                None => None,
            };
            content::set_environment(&mut bridge.editor, &mut bridge.scene, e.as_ref())?;
            Ok(json!({"environment": content::environment_of(&bridge.scene)}))
        }
        "game_export" => {
            let folder = Path::new(text(args, "folder").ok_or("folder is required")?);
            let assets = crate::shipped::collect(bridge);
            crate::editor::EditorState::new().cook_shipped_scene(
                folder,
                &assets,
                None,
                aether_render::PlatformTarget::PcDx12Ultra,
            )?;
            let pak = folder.join("game.apak");
            let bytes = std::fs::metadata(&pak)
                .map_err(|e| format!("export wrote no package: {e}"))?
                .len();
            Ok(json!({
                "package": pak,
                "bytes": bytes,
                "entities": assets.scene.len(),
                "meshes": assets.meshes.len(),
                "textures": assets.textures.len(),
                "missing_assets": assets.missing,
            }))
        }
        "commands" => Ok(json!({
            "commands": all()
                .map(|c| json!({
                    "name": c.name,
                    "title": c.title,
                    "category": c.category,
                    "doc": c.doc,
                    "args": c.params.iter().map(|p| json!({
                        "name": p.name, "type": kind_name(p.kind), "required": p.required, "doc": p.doc,
                    })).collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>()
        })),
        other => Err(format!("unknown command '{other}'")),
    }
}

/// Run one editor command. The caller re-syncs the renderer when [`changes_scene`] says so.
pub fn execute(
    bridge: &mut UnifiedBridge,
    renderer: &mut Renderer,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let result = match HOST_COMMANDS.iter().find(|c| c.name == name) {
        Some(spec) => {
            aether_editor::validate_args(spec, args)?;
            if bridge.editor.is_dragging() {
                return Err("finish or cancel the current drag first".into());
            }
            run_host(bridge, renderer, name, args)
        }
        None => bridge.editor.execute(&mut bridge.scene, name, args),
    };
    bridge.selected_entity = bridge.editor.primary();
    result
}

/// Whether a successful run of `name` can change what is rendered.
pub fn changes_scene(name: &str) -> bool {
    matches!(
        name,
        "scene_new" | "scene_open" | "project_open" | "asset_reimport" | "asset_import"
    ) || find(name).is_some_and(|c| matches!(c.kind, CommandKind::Edit | CommandKind::History))
}

/// Selection as entity ids, primary last.
pub fn selection(bridge: &UnifiedBridge) -> &[EntityId] {
    &bridge.editor.selection
}
