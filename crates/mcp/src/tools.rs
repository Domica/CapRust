//! MCP tool definitions and handlers.
//!
//! Two groups:
//! - read-only â€” pure inspection of `ProjectState`
//! - mutating  â€” every change goes through `UndoStack::execute`, per
//!   DIRECTIVES Â§6 and Â§35.3. No direct mutation of `ProjectState`.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use caprust_core::aspect_ratio::AspectRatio;
use caprust_core::clip::{Clip, ClipType};
use caprust_core::commands::add_media::AddMediaCommand;
use caprust_core::commands::ripple::RippleInsertCommand;
use caprust_core::commands::set_clip::SetClipCommand;
use caprust_core::commands::set_effect::{
    AddEffectCommand, RemoveEffectCommand, SetTransitionCommand, SetTransitionDurationCommand,
};
use caprust_core::commands::split_clip::SplitClipCommand;
use caprust_core::commands::UndoStack;
use caprust_core::frame_rate::FrameRate;
use caprust_core::media::MediaKind;
use caprust_core::project::ProjectState;
use caprust_core::project_io;
use serde_json::{json, Value};
use uuid::Uuid;

pub fn definitions() -> Vec<Value> {
    let defs = vec![
        // â”€â”€ read-only â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
        json!({
            "name": "get_project_summary",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "Return project name, dimensions, frame rate, total duration, and counts.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "list_tracks",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "List all tracks with index, kind, name, and header chips.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "list_clips",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "List clips. Optional track_index filters to a single track.",
            "inputSchema": {
                "type": "object",
                "properties": { "track_index": { "type": "integer", "minimum": 0 } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_media",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "List media library items.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        // â”€â”€ mutating â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
        json!({
            "name": "move_clip",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Move a clip to a new start time (and optionally a new track).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":  { "type": "string" },
                    "to_ms":    { "type": "integer", "minimum": 0 },
                    "to_track": { "type": "integer", "minimum": 0 }
                },
                "required": ["clip_id", "to_ms"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "split_clip",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Split a clip at an absolute timeline position.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id": { "type": "string" },
                    "at_ms":   { "type": "integer", "minimum": 0 }
                },
                "required": ["clip_id", "at_ms"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "remove_effect",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Remove one applied effect or filter from a clip, by the same id `apply_preset` used to add it. `list_clips` reports the applied ids.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":   { "type": "string" },
                    "effect_id": { "type": "string" }
                },
                "required": ["clip_id", "effect_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_transition",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Set or clear the in/out transition on a clip. transition_id=null clears. Pass `duration_ms` to also change the transition length; it is ignored when clearing. Effective length is clamped to half of either neighbouring clip, so a request above that returns the clamped value.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":       { "type": "string" },
                    "edge":          { "type": "string", "enum": ["in", "out"] },
                    "transition_id": { "type": ["string", "null"] },
                    "duration_ms":   { "type": "integer", "minimum": 1, "maximum": 5000,
                                       "description": "Optional. Changes the transition length in milliseconds. The clip and every clip after it on the same track shift so the overlap stays exact." }
                },
                "required": ["clip_id", "edge", "transition_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_clip_volume",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Set static volume in dB (-60.0 .. 20.0).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id": { "type": "string" },
                    "db":      { "type": "number" }
                },
                "required": ["clip_id", "db"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_clip_speed",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Set playback speed (0.1 .. 100.0). 1.0 is normal.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id": { "type": "string" },
                    "speed":   { "type": "number" }
                },
                "required": ["clip_id", "speed"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_clip_fade",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Set audio fade in/out durations in ms. At least one must be supplied.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":     { "type": "string" },
                    "fade_in_ms":  { "type": "integer", "minimum": 0 },
                    "fade_out_ms": { "type": "integer", "minimum": 0 }
                },
                "required": ["clip_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_clip_duration",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Set a clip's duration in ms (extend or shorten it). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":     { "type": "string" },
                    "duration_ms": { "type": "integer", "minimum": 1 }
                },
                "required": ["clip_id", "duration_ms"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "add_clip_to_timeline",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Insert a clip from the media library onto a track at a given time.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "media_id":    { "type": "string" },
                    "track_index": { "type": "integer", "minimum": 0 },
                    "start_ms":    { "type": "integer", "minimum": 0 }
                },
                "required": ["media_id", "track_index", "start_ms"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "preview_transport",
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
            "description": "Drive the preview: `play`, `pause`, `toggle`, or `seek` to `at_ms`. Seeks are clamped to the project duration.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "pause", "toggle", "seek", "seek_back", "seek_fwd"] },
                    "at_ms": { "type": "integer", "minimum": 0, "description": "Required for `seek`." },
                    "by_ms": { "type": "integer", "minimum": 1, "description": "Step for `seek_back` and `seek_fwd`. Defaults to 5000." }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "preview_status",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "Whether the preview is playing and where its playhead is, in milliseconds.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "export_settings",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "The export settings the computer will use, each with the accepted values. Change one with `set_export_setting`.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "set_export_setting",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Change one export setting, using a value from `export_settings`.",
            "inputSchema": {
                "type": "object",
                "properties": { "key": { "type": "string" }, "value": { "type": "string" } },
                "required": ["key", "value"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "preview_frame",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "The current preview frame as base64 JPEG. Returns `frame: null` before the first frame has decoded, which is normal. `width` caps the longest side; 320 is a sensible default for a phone.",
            "inputSchema": {
                "type": "object",
                "properties": { "width": { "type": "integer", "minimum": 64, "maximum": 1280 } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "start_export",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Start an export of the open project to `destination`. Returns as soon as it is accepted; poll `export_status` for progress.",
            "inputSchema": {
                "type": "object",
                "properties": { "destination": { "type": "string" } },
                "required": ["destination"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "export_status",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "Export progress as `progress` (0..1) and `destination`, plus whether anything has started.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "list_recent_projects",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "List recently opened projects, newest first. Each entry carries the `path` that `open_project` expects.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "open_project",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Switch the running CapRust session to another project. Undo history and open media are not carried over.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_assets",
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
            "description": "List the ids of the transition, effect and filter presets that can be applied to a clip. Returns three arrays under `transitions`, `effects` and `filters`.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "apply_preset",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Apply a transition, effect or filter preset to a clip. `preset_id` \"none\" clears a transition or filter. Effects are added; there is no \"none\" effect.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "clip_id":   { "type": "string" },
                    "kind":      { "type": "string", "enum": ["transition", "effect", "filter"] },
                    "preset_id": { "type": "string" },
                    "edge":      { "type": "string", "enum": ["in", "out"], "description": "Which edge a transition attaches to. Defaults to \"in\". Ignored for effects and filters." }
                },
                "required": ["clip_id", "kind", "preset_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "undo",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Undo the last mutating operation.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "redo",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Redo the last undone operation.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "save_project",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Save the project to the path it was loaded from.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "new_project",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Discard the current project and start a fresh one. The new project is written to `path` (default: the path the current project was loaded from) and becomes the open project immediately. `aspect` is \"WxH\" (16:9, 9:16, 4:5, 1:1, 2:1, 21:9 or any custom ratio); `fps` is one of 24, 25, 29.97, 30, 60. Omitted fields keep the current project's values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "aspect": { "type": "string", "description": "Aspect ratio as \"WxH\", e.g. \"9:16\"." },
                    "base_resolution": { "type": "integer", "minimum": 480, "maximum": 2160 },
                    "fps": { "type": "number", "description": "24, 25, 29.97, 30 or 60." },
                    "path": { "type": "string", "description": "Project file to write. Defaults to the current project path." }
                },
                "required": ["name"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "add_media",
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
            "description": "Register a file from disk into the project's media library. Kind is inferred from extension unless kind is supplied.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "kind": { "type": "string", "enum": ["video", "audio", "image"] }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        }),
    ];
    // Every tool declares its four hints literally in its definition above:
    // m8ven.ai reads the source statically (it could not run the server) and
    // a dynamic attachment here is invisible to that check. `annotations_for`
    // stays as the single source of truth and this loop guards against drift.
    for def in &defs {
        let name = def["name"]
            .as_str()
            .expect("tool definition without a name");
        let (read_only, destructive, idempotent) = annotations_for(name);
        let ann = &def["annotations"];
        assert_eq!(ann["readOnlyHint"], read_only, "{name}: readOnlyHint drift");
        assert_eq!(
            ann["destructiveHint"], destructive,
            "{name}: destructiveHint drift"
        );
        assert_eq!(
            ann["idempotentHint"], idempotent,
            "{name}: idempotentHint drift"
        );
        assert_eq!(ann["openWorldHint"], false, "{name}: openWorldHint drift");
    }
    defs
}

/// (readOnlyHint, destructiveHint, idempotentHint) per tool. openWorldHint is
/// false for all of them: every tool acts on the local project/session only.
fn annotations_for(name: &str) -> (bool, bool, bool) {
    match name {
        // Pure inspection of project or session state: no side effects, and
        // repeating the call returns the same answer.
        "get_project_summary"
        | "list_tracks"
        | "list_clips"
        | "list_media"
        | "list_assets"
        | "list_recent_projects"
        | "preview_status"
        | "preview_frame"
        | "export_settings"
        | "export_status" => (true, false, true),
        // State-changing: project edits, session switches, settings, export
        // and save. Undoable where it applies, but every call is a new undo
        // entry, so not idempotent; marked destructive so clients can ask
        // for confirmation first.
        "move_clip"
        | "split_clip"
        | "remove_effect"
        | "set_transition"
        | "set_clip_volume"
        | "set_clip_speed"
        | "set_clip_fade"
        | "set_clip_duration"
        | "add_clip_to_timeline"
        | "apply_preset"
        | "undo"
        | "redo"
        | "save_project"
        | "new_project"
        | "add_media"
        | "open_project"
        | "set_export_setting"
        | "start_export" => (false, true, false),
        // Drives playback: a side effect, but not destructive, and repeating
        // the call is not a no-op (`toggle` twice flips back).
        "preview_transport" => (false, false, false),
        other => panic!("unknown MCP tool: {other}"),
    }
}

pub fn call<'a, 's>(
    name: &str,
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
    project_path: &Path,
    // Two lifetimes, deliberately. `&mut dyn Trait` would tie the
    // borrow to the trait object's lifetime, and `&mut` is invariant in
    // its target -- so the reborrow a caller has at hand could never be
    // passed in. Naming the object lifetime separately lets the short
    // borrow and the long object lifetime be different values.
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    match name {
        // read-only
        "get_project_summary" => get_project_summary(project),
        "list_tracks" => list_tracks(project),
        "list_clips" => list_clips(project, args),
        "list_media" => list_media(project),
        "list_assets" => list_assets(),
        "list_recent_projects" => list_recent_projects(session),
        "preview_frame" => preview_frame(args, session),
        "preview_transport" => preview_transport(args, session),
        "preview_status" => preview_status(session),
        "export_settings" => export_settings(session),
        "set_export_setting" => set_export_setting(args, session),
        "start_export" => start_export(args, session),
        "export_status" => export_status(session),
        "open_project" => open_project(args, session),
        // mutating
        "move_clip" => move_clip(args, project, undo),
        "split_clip" => split_clip(args, project, undo),
        "set_transition" => set_transition(args, project, undo),
        "set_clip_volume" => set_clip_volume(args, project, undo),
        "set_clip_speed" => set_clip_speed(args, project, undo),
        "set_clip_fade" => set_clip_fade(args, project, undo),
        "set_clip_duration" => set_clip_duration(args, project, undo),
        "add_clip_to_timeline" => add_clip_to_timeline(args, project, undo),
        "apply_preset" => apply_preset(args, project, undo),
        "remove_effect" => remove_effect(args, project, undo),
        "undo" => do_undo(project, undo),
        "redo" => do_redo(project, undo),
        "save_project" => save_project(project, project_path),
        "new_project" => new_project(args, project, undo, project_path),
        "add_media" => add_media(args, project, undo),
        other => bail!("unknown tool: {other}"),
    }
}

// â”€â”€ helpers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn parse_uuid(args: &Value, key: &str) -> Result<Uuid> {
    let s = args
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("missing or non-string `{key}`"))?;
    Uuid::parse_str(s).with_context(|| format!("invalid UUID in `{key}`: {s}"))
}

fn parse_u64(args: &Value, key: &str) -> Result<u64> {
    args.get(key)
        .and_then(Value::as_u64)
        .with_context(|| format!("missing or non-integer `{key}`"))
}

fn parse_f32(args: &Value, key: &str) -> Result<f32> {
    let n = args
        .get(key)
        .and_then(Value::as_f64)
        .with_context(|| format!("missing or non-number `{key}`"))?;
    Ok(n as f32)
}

fn clip_kind_str(t: &ClipType) -> String {
    let dbg = format!("{t:?}");
    dbg.split([' ', '{', '('])
        .next()
        .unwrap_or("Unknown")
        .to_string()
}

fn clip_exists(project: &ProjectState, id: Uuid) -> Result<()> {
    if project.clips().iter().any(|c| c.id == id) {
        Ok(())
    } else {
        bail!("no clip with id {id}")
    }
}

// â”€â”€ read-only handlers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// The preset ids a client can choose from.
///
/// Ids only. A client that can draw previews wants thumbnails and
/// labels; one that cannot -- a phone over a socket -- wants a list it
/// can render in a plain ListView without shipping an asset pipeline
/// for it. Both are served by this; the extra fields are simply
/// absent rather than null, so a client checking `has("thumb")` gets
/// a clean false.
fn list_assets() -> Result<String> {
    use caprust_core::presets::{table, PresetKind};
    let ids = |k: PresetKind| -> Vec<Value> { table(k).iter().map(|p| json!(p.id)).collect() };
    Ok(json!({
        "transitions": ids(PresetKind::Transition),
        "effects": ids(PresetKind::Effect),
        "filters": ids(PresetKind::Filter),
    })
    .to_string())
}

/// The recent-projects list, newest first.
///
/// Returns the full path alongside the display name because `path` is
/// what `open_project` takes. A client showing a name and sending back
/// an index would break the moment the list is re-sorted, which is
/// exactly what opening a project does.
fn list_recent_projects<'a, 's>(
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server is pinned to one project and has no recent list");
    };
    let items = s.recent();
    let arr: Vec<Value> = items
        .iter()
        .map(|r| {
            json!({
                "path": r.path,
                "name": r.name,
                "clip_count": r.clip_count,
                "duration_ms": r.duration_ms,
                "last_opened": r.last_opened,
            })
        })
        .collect();
    // `count` is redundant with the array length and stays in the
    // response deliberately: an empty array and an empty recent list
    // are the same thing here, and a client that cannot tell "the
    // desktop has no recent projects" from "the call silently failed"
    // has no way to report which one happened.
    Ok(json!({ "projects": arr, "count": items.len() }).to_string())
}

/// Switch the host to another project.
///
/// Validates the path before asking. The host is the one that decides
/// whether a project can actually be loaded -- it may need to save
/// first, or may have media locked -- so a failure here is the host's
/// message, passed through rather than replaced.
fn open_project<'a, 's>(
    args: &Value,
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server is pinned to one project and cannot switch");
    };
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .context("missing or non-string `path`")?;
    if path.trim().is_empty() {
        bail!("`path` is empty");
    }
    let p = std::path::PathBuf::from(path);
    if !p.exists() {
        bail!("no file at {path}");
    }
    if p.extension().and_then(|e| e.to_str()) != Some("caprust") {
        bail!("{path} is not a .caprust file");
    }
    s.request_open(&p).map_err(anyhow::Error::msg)?;
    Ok(json!({ "ok": true, "opening": path }).to_string())
}

/// Drive the preview transport.
fn preview_transport<'a, 's>(
    args: &Value,
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server has no preview");
    };
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .context("missing or non-string `action`")?;
    let at_ms = args.get("at_ms").and_then(Value::as_u64);
    let by_ms = args
        .get("by_ms")
        .and_then(Value::as_u64)
        // Five seconds matches the desktop transport. A client that
        // omits it gets the same step the buttons on the computer do.
        .unwrap_or(5000)
        .max(1);
    if action == "seek" && at_ms.is_none() {
        bail!("`seek` needs `at_ms`");
    }
    // The relative seeks need the current position to be relative to,
    // and the host is the only one that knows it.
    let at_ms = match action {
        "seek_back" => Some(
            s.preview_status()
                .map(|(_, at)| at)
                .unwrap_or(0)
                .saturating_sub(by_ms),
        ),
        "seek_fwd" => Some(s.preview_status().map(|(_, at)| at).unwrap_or(0) + by_ms),
        _ => at_ms,
    };
    let handled = s
        .preview_transport(action, at_ms)
        .map_err(anyhow::Error::msg)?;
    Ok(json!({ "ok": true, "handled": handled }).to_string())
}

fn preview_status<'a, 's>(
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server has no preview");
    };
    match s.preview_status() {
        Some((playing, at_ms)) => Ok(json!({ "playing": playing, "at_ms": at_ms }).to_string()),
        // No status is a valid answer from a host that has no preview,
        // and reporting it as an error would put a red line on a screen
        // that is working exactly as the host allows.
        None => Ok(json!({ "playing": false, "at_ms": Value::Null }).to_string()),
    }
}

/// The export settings and the values each one accepts.
///
/// The host owns the vocabulary. A client that hardcoded a list of
/// resolutions would break the day the desktop adds one, and would
/// happily send a value the encoder has never heard of.
fn export_settings<'a, 's>(
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server cannot export");
    };
    let Some(v) = s.export_settings() else {
        bail!("this host does not expose its export settings");
    };
    Ok(v.to_string())
}

fn set_export_setting<'a, 's>(
    args: &Value,
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server cannot export");
    };
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .context("missing or non-string `key`")?;
    let value = args
        .get("value")
        .and_then(Value::as_str)
        .context("missing or non-string `value`")?;
    s.set_export_setting(key, value)
        .map_err(anyhow::Error::msg)?;
    Ok(json!({ "ok": true, "key": key, "value": value }).to_string())
}

/// The current preview frame, base64 JPEG.
///
/// `Ok(None)` from the host is a real answer, not an error: nothing has
/// decoded yet. Reporting that as a failure would make the client show
/// an error on a preview that is merely still warming up.
fn preview_frame<'a, 's>(
    args: &Value,
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let width = args
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(320)
        .clamp(64, 1280) as u32;
    let Some(s) = session else {
        bail!("this server has no preview");
    };
    match s.preview_frame(width).map_err(anyhow::Error::msg)? {
        Some(jpeg) => Ok(json!({
            "frame": jpeg,
            "encoding": "jpeg",
            "width": width,
        })
        .to_string()),
        None => Ok(json!({ "frame": Value::Null }).to_string()),
    }
}

/// Ask the host to export.
///
/// The destination is validated here, not by the host: an empty path
/// would otherwise be reported as a vague failure after the UI has
/// already opened its export window.
fn start_export<'a, 's>(
    args: &Value,
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server cannot export");
    };
    let dest = args
        .get("destination")
        .and_then(Value::as_str)
        .context("missing or non-string `destination`")?;
    if dest.trim().is_empty() {
        bail!("`destination` is empty");
    }
    s.request_export(dest).map_err(anyhow::Error::msg)?;
    Ok(json!({ "ok": true, "destination": dest }).to_string())
}

fn export_status<'a, 's>(
    session: Option<&'s mut (dyn crate::server::SessionControl + 'a)>,
) -> Result<String> {
    let Some(s) = session else {
        bail!("this server cannot export");
    };
    let p = s.export_progress();
    Ok(json!({
        "started": p.is_some(),
        "progress": p,
    })
    .to_string())
}

fn get_project_summary(p: &ProjectState) -> Result<String> {
    let total_duration_ms: u64 = p
        .clips()
        .iter()
        .map(|c| c.start_time_ms.saturating_add(c.duration_ms))
        .max()
        .unwrap_or(0);

    let summary = json!({
        "name": p.name,
        "aspect_ratio": format!("{:?}", p.aspect_ratio),
        "base_resolution": p.base_resolution,
        "frame_rate": format!("{:?}", p.frame_rate),
        "locale": p.locale,
        "total_duration_ms": total_duration_ms,
        "clip_count": p.clips().len(),
        "track_count": p.tracks().len(),
        "media_count": p.media().items.len(),
    });
    Ok(serde_json::to_string_pretty(&summary)?)
}

fn list_tracks(p: &ProjectState) -> Result<String> {
    let arr: Vec<Value> = p
        .tracks()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({
                "index": i,
                "id": t.id,
                "name": t.name,
                "kind": format!("{:?}", t.kind),
                "muted": t.muted,
                "visible": t.visible,
                "locked": t.locked,
                "pinned": t.pinned,
                "height": t.height,
            })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&arr)?)
}

fn list_clips(p: &ProjectState, args: &Value) -> Result<String> {
    let track_filter: Option<usize> = args
        .get("track_index")
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let arr: Vec<Value> = p
        .clips()
        .iter()
        .filter(|c| track_filter.is_none_or(|t| c.track_index == t))
        .map(|c| {
            json!({
                "id": c.id,
                "track_index": c.track_index,
                "start_time_ms": c.start_time_ms,
                "duration_ms": c.duration_ms,
                "kind": clip_kind_str(&c.clip_type),
                "media_id": c.media_id,
                "name": p.media().items.iter().find(|m| c.media_id == Some(m.id)).map(|m| m.name.clone()).unwrap_or_default(),
                "speed": c.speed,
                "reversed": c.reversed,
                "flip_h": c.flip_h,
                "flip_v": c.flip_v,
                "volume_db": c.volume_db,
                // Fade lengths so a client can show whether a fade is on
                // and toggle it without guessing.
                "fade_in_ms": c.fade_in_ms,
                "fade_out_ms": c.fade_out_ms,
                "transition_in": c.transition_in,
                "transition_out": c.transition_out,
                // Duration and the shift it produced. Without these a
                // client can set a transition but cannot read back what
                // was actually stored, and the render clamps the request
                // to half of either neighbouring clip, so the value the
                // client sent is not always the value in effect.
                "transition_duration_ms": c.transition_duration_ms,
                "applied_xfade_shift_ms": c.applied_xfade_shift_ms,
                // The applied effect/filter instances, so a client can
                // show what is on a clip and remove one by id rather
                // than guessing which is which.
                "effects": c.effects.iter().map(|e| json!({
                    "effect_id": e.effect_id,
                    "amount": e.amount,
                    "enabled": e.enabled,
                })).collect::<Vec<_>>(),
                "lut": c.lut,
            })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&arr)?)
}

fn list_media(p: &ProjectState) -> Result<String> {
    let arr: Vec<Value> = p
        .media()
        .items
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "name": m.name,
                "path": m.path,
                "kind": format!("{:?}", m.kind),
                "duration_ms": m.duration_ms,
                "size_bytes": m.size_bytes,
                "added_at": m.added_at,
                "probe_done": m.probe_done,
                "thumb_done": m.thumb_done,
            })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&arr)?)
}

// â”€â”€ mutating handlers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn move_clip(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let to_ms = parse_u64(args, "to_ms")?;
    clip_exists(project, clip_id)?;

    let mut cmd = SetClipCommand::new(clip_id).start_time_ms(to_ms);
    if let Some(t) = args.get("to_track").and_then(Value::as_u64) {
        cmd = cmd.track_index(t as usize);
    }

    undo.execute(Box::new(cmd), project)?;
    Ok(json!({ "ok": true, "clip_id": clip_id }).to_string())
}

fn split_clip(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let at_ms = parse_u64(args, "at_ms")?;
    clip_exists(project, clip_id)?;

    undo.execute(Box::new(SplitClipCommand::new(clip_id, at_ms)), project)?;
    Ok(json!({ "ok": true }).to_string())
}

/// Apply one asset-browser preset to a clip.
///
/// Mirrors exactly what the desktop does with a clicked preset card,
/// including which command backs each kind. The reason it is one tool
/// rather than three is that the desktop's own handler already treats
/// them as one action -- Effects and Filters are the same command on
/// different tables, and Transitions differ only in which edge they
/// touch -- so splitting them here would invite a client to invent a
/// fourth interpretation.
///
/// The id is validated against the table before anything runs. An
/// unknown id would otherwise reach `build_one_effect`, match no arm,
/// and render as no change at all: a silent no-op that looks like
/// success on both sides.
fn apply_preset(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    use caprust_core::presets::{self, PresetKind};

    let clip_id = parse_uuid(args, "clip_id")?;
    let kind_str = args
        .get("kind")
        .and_then(Value::as_str)
        .context("missing or non-string `kind`")?;
    let kind = PresetKind::parse(kind_str).with_context(|| {
        format!("`kind` must be transition, effect or filter, got {kind_str:?}")
    })?;
    let preset_id = args
        .get("preset_id")
        .and_then(Value::as_str)
        .context("missing or non-string `preset_id`")?;

    if !presets::contains(kind, preset_id) {
        bail!(
            "`{preset_id}` is not a {} preset; call list_assets for the valid ids",
            kind.as_str()
        );
    }
    clip_exists(project, clip_id)?;

    match kind {
        PresetKind::Transition => {
            let edge = args.get("edge").and_then(Value::as_str).unwrap_or("in");
            let in_edge = match edge {
                "in" => true,
                "out" => false,
                other => bail!("`edge` must be \"in\" or \"out\", got {other:?}"),
            };
            let t = (preset_id != presets::CLEAR).then(|| preset_id.to_string());
            undo.execute(
                Box::new(SetTransitionCommand::new(clip_id, in_edge, t)),
                project,
            )?;
        }
        PresetKind::Effect | PresetKind::Filter => {
            // No "none" in the effects table, so there is nothing to
            // clear here: the caller removes the instance by id.
            undo.execute(Box::new(AddEffectCommand::new(clip_id, preset_id)), project)?;
        }
    }
    Ok(json!({ "ok": true, "kind": kind.as_str(), "preset_id": preset_id }).to_string())
}

fn set_transition(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let edge = args
        .get("edge")
        .and_then(Value::as_str)
        .context("missing or non-string `edge`")?;
    let in_edge = match edge {
        "in" => true,
        "out" => false,
        other => bail!("`edge` must be \"in\" or \"out\", got {other:?}"),
    };
    let transition_id = args.get("transition_id").and_then(|v| {
        if v.is_null() {
            None
        } else {
            v.as_str().map(String::from)
        }
    });
    clip_exists(project, clip_id)?;

    let still_set = transition_id.is_some();

    undo.execute(
        Box::new(SetTransitionCommand::new(clip_id, in_edge, transition_id)),
        project,
    )?;

    // Duration is a second, separate command so that setting a
    // transition and then changing its length are two undoable steps,
    // matching what the desktop panel does. Skipped when clearing: a
    // cleared transition has no length to set, and writing one would
    // leave a stale value behind for the next transition to inherit.
    let requested_duration = args.get("duration_ms").and_then(Value::as_u64);
    if still_set {
        if let Some(ms) = requested_duration {
            if !(1..=5000).contains(&ms) {
                bail!("duration_ms out of range 1 .. 5000 (got {ms})");
            }
            undo.execute(
                Box::new(SetTransitionDurationCommand::new(clip_id, ms)),
                project,
            )?;
        }
    }

    // Report what was actually stored rather than what was asked for.
    // The render clamps to half of either neighbouring clip, so a
    // request for 3000 on a 2s clip is honoured as 1000 and a client
    // that trusted its own input would draw the wrong overlap.
    let (stored_id, stored_dur, stored_shift, stored_start) = project
        .clips()
        .iter()
        .find(|c| c.id == clip_id)
        .map(|c| {
            let id = if in_edge {
                c.transition_in.clone()
            } else {
                c.transition_out.clone()
            };
            (
                id,
                c.transition_duration_ms,
                c.applied_xfade_shift_ms,
                c.start_time_ms,
            )
        })
        .unwrap_or((None, 0, 0, 0));

    Ok(json!({
        "ok": true,
        "transition_id": stored_id,
        "duration_ms": stored_dur,
        "applied_shift_ms": stored_shift,
        "start_time_ms": stored_start,
    })
    .to_string())
}

fn remove_effect(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let effect_id = args
        .get("effect_id")
        .and_then(Value::as_str)
        .context("missing or non-string `effect_id`")?
        .to_string();
    clip_exists(project, clip_id)?;

    // Say so when there was nothing to remove. Silently succeeding
    // leaves the client showing an effect the project does not have,
    // and the user has no way to tell which side is wrong.
    let present = project
        .clips()
        .iter()
        .find(|c| c.id == clip_id)
        .is_some_and(|c| c.effects.iter().any(|e| e.effect_id == effect_id));
    if !present {
        bail!("clip has no effect `{effect_id}`; call list_clips to see what is applied");
    }

    undo.execute(
        Box::new(RemoveEffectCommand::new(clip_id, effect_id.clone())),
        project,
    )?;
    Ok(json!({ "ok": true, "removed": effect_id }).to_string())
}

fn set_clip_volume(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let db = parse_f32(args, "db")?;
    if !(-60.0..=20.0).contains(&db) {
        bail!("db out of range -60.0 .. 20.0 (got {db})");
    }
    clip_exists(project, clip_id)?;

    let cmd = SetClipCommand::new(clip_id).volume_db(db);
    undo.execute(Box::new(cmd), project)?;
    Ok(json!({ "ok": true, "db": db }).to_string())
}

fn set_clip_speed(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let speed = parse_f32(args, "speed")?;
    if !(0.1..=100.0).contains(&speed) {
        bail!("speed out of range 0.1 .. 100.0 (got {speed})");
    }
    clip_exists(project, clip_id)?;

    let cmd = SetClipCommand::new(clip_id).speed(speed);
    undo.execute(Box::new(cmd), project)?;
    Ok(json!({ "ok": true, "speed": speed }).to_string())
}

fn set_clip_fade(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let fade_in = args.get("fade_in_ms").and_then(Value::as_u64);
    let fade_out = args.get("fade_out_ms").and_then(Value::as_u64);
    if fade_in.is_none() && fade_out.is_none() {
        bail!("at least one of `fade_in_ms` / `fade_out_ms` is required");
    }
    clip_exists(project, clip_id)?;

    let mut cmd = SetClipCommand::new(clip_id);
    if let Some(v) = fade_in {
        cmd = cmd.fade_in_ms(v);
    }
    if let Some(v) = fade_out {
        cmd = cmd.fade_out_ms(v);
    }

    undo.execute(Box::new(cmd), project)?;
    Ok(json!({ "ok": true }).to_string())
}

fn set_clip_duration(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
) -> Result<String> {
    let clip_id = parse_uuid(args, "clip_id")?;
    let duration_ms = args
        .get("duration_ms")
        .and_then(Value::as_u64)
        .context("missing or non-integer `duration_ms`")?;
    if duration_ms == 0 {
        bail!("duration_ms must be at least 1");
    }
    clip_exists(project, clip_id)?;
    let cmd = SetClipCommand::new(clip_id).duration_ms(duration_ms);
    undo.execute(Box::new(cmd), project)?;
    Ok(json!({ "ok": true, "duration_ms": duration_ms }).to_string())
}

fn add_clip_to_timeline(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
) -> Result<String> {
    let media_id = parse_uuid(args, "media_id")?;
    let track_index = args
        .get("track_index")
        .and_then(Value::as_u64)
        .context("missing or non-integer `track_index`")? as usize;
    let start_ms = parse_u64(args, "start_ms")?;

    if track_index >= project.tracks().len() {
        bail!(
            "track_index {track_index} out of bounds (0..{})",
            project.tracks().len()
        );
    }

    let media = project
        .media()
        .items
        .iter()
        .find(|m| m.id == media_id)
        .with_context(|| format!("no media with id {media_id}"))?;

    let path = media.path.clone();
    let kind = media.kind;
    let media_id = media.id;
    // A freshly imported file can have media.duration_ms == 0 (stills never
    // report a duration, and on Android a probe can fail to run). A 0 ms clip
    // makes total_duration_sec 0, so the preview renders nothing and there is
    // no frame to play. Seed any unprobed media with the same 3 s default the
    // desktop's OS-drop path uses, and leave source_duration_ms = 0 so the
    // probe can replace the placeholder with the real length when it lands.
    let unprobed = media.duration_ms == 0;
    let dur = if unprobed { 3_000 } else { media.duration_ms };

    let mut clip = match kind {
        MediaKind::Video => Clip::new_video(&path, track_index, start_ms, dur),
        MediaKind::Audio => Clip::new_audio(&path, track_index, start_ms, dur),
        MediaKind::Image => Clip::new_image(&path, track_index, start_ms, dur),
    };
    if unprobed {
        clip.source_duration_ms = 0;
    }
    // The clip has to know which media it came from. The render graph
    // asks the media item whether the file has an audio stream, and a
    // clip that does not say leaves it guessing: a video without
    // sound was taken for one with sound, and the render asked ffmpeg
    // for a stream that is not there.
    clip.media_id = Some(media_id);
    let new_id = clip.id;

    undo.execute(Box::new(RippleInsertCommand::new(clip)), project)?;
    // The result carries both ids: the media source and the clip.
    // A UUID must be a string; `.to_string()` is on `Uuid` here,
    // not on an `Option<Uuid>`.
    Ok(json!({
        "ok": true,
        "media_id": media_id.to_string(),
        "clip_id": new_id.to_string(),
    })
    .to_string())
}

fn do_undo(project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    undo.undo(project)?;
    Ok(json!({ "ok": true }).to_string())
}

fn do_redo(project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    undo.redo(project)?;
    Ok(json!({ "ok": true }).to_string())
}

fn save_project(project: &ProjectState, path: &Path) -> Result<String> {
    project_io::save_project(project, path)?;
    Ok(json!({ "ok": true, "path": path.display().to_string() }).to_string())
}

/// Parse an aspect ratio given as "WxH" (e.g. "16:9"). The known presets
/// map onto their `AspectRatio` variant; anything else becomes Custom.
fn parse_aspect(s: &str) -> Result<AspectRatio> {
    let s = s.trim();
    let (w, h) = s
        .split_once(':')
        .with_context(|| format!("aspect must look like \"16:9\", got {s:?}"))?;
    let w: u32 = w
        .trim()
        .parse()
        .with_context(|| format!("aspect width must be an integer, got {w:?}"))?;
    let h: u32 = h
        .trim()
        .parse()
        .with_context(|| format!("aspect height must be an integer, got {h:?}"))?;
    if w == 0 || h == 0 {
        bail!("aspect sides must be positive, got {s:?}");
    }
    Ok(match (w, h) {
        (16, 9) => AspectRatio::Landscape16x9,
        (9, 16) => AspectRatio::Portrait9x16,
        (4, 5) => AspectRatio::Portrait4x5,
        (1, 1) => AspectRatio::Square1x1,
        (2, 1) => AspectRatio::Cinema2x1,
        (21, 9) => AspectRatio::Widescreen21x9,
        _ => AspectRatio::Custom(w, h),
    })
}

/// Parse an fps value onto the exact-rational `FrameRate` presets.
fn parse_fps(v: f64) -> Result<FrameRate> {
    let near = |x: f64| (v - x).abs() < 0.01;
    if near(24.0) {
        Ok(FrameRate::FPS24)
    } else if near(25.0) {
        Ok(FrameRate::FPS25)
    } else if near(29.97) {
        Ok(FrameRate::FPS29_97)
    } else if near(30.0) {
        Ok(FrameRate::FPS30)
    } else if near(60.0) {
        Ok(FrameRate::FPS60)
    } else {
        bail!("unsupported fps {v}; use one of 24, 25, 29.97, 30, 60")
    }
}

/// Start a fresh project: reset the state, apply the requested name /
/// format, write it to disk (so a phone daemon restart finds it) and
/// clear the undo history, which belonged to the discarded project.
fn new_project(
    args: &Value,
    project: &mut ProjectState,
    undo: &mut UndoStack,
    project_path: &Path,
) -> Result<String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .context("missing or non-string `name`")?
        .trim();
    if name.is_empty() {
        bail!("`name` is empty");
    }
    let aspect = match args.get("aspect").and_then(Value::as_str) {
        Some(s) => parse_aspect(s)?,
        None => project.aspect_ratio.clone(),
    };
    let base_resolution = match args.get("base_resolution").and_then(Value::as_u64) {
        Some(v) => u32::try_from(v).context("`base_resolution` does not fit in u32")?,
        None => project.base_resolution,
    };
    let frame_rate = match args.get("fps").and_then(Value::as_f64) {
        Some(v) => parse_fps(v)?,
        None => project.frame_rate,
    };
    // `path` names the project *file*; without it the current project
    // path is reused (on the phone daemon that is the pinned file).
    let file = match args.get("path").and_then(Value::as_str).map(str::trim) {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => project_path.to_path_buf(),
    };

    let mut fresh = ProjectState::default();
    fresh.name = name.to_string();
    fresh.aspect_ratio = aspect;
    fresh.base_resolution = base_resolution;
    fresh.frame_rate = frame_rate;
    // The desktop UI keeps the project *folder* here and derives the
    // file name from it; keep that convention so a desktop session
    // driven over MCP still saves to the same place on Ctrl+S.
    if let Some(parent) = file.parent() {
        fresh.project_path = Some(parent.to_string_lossy().to_string());
    }
    fresh.models_mut().merge_missing_defaults();
    project_io::save_project(&fresh, &file)?;

    *project = fresh;
    *undo = UndoStack::new();
    Ok(json!({
        "ok": true,
        "path": file.display().to_string(),
        "name": project.name,
        "aspect_ratio": format!("{:?}", project.aspect_ratio),
        "base_resolution": project.base_resolution,
        "frame_rate": project.frame_rate.label(),
    })
    .to_string())
}

fn add_media(args: &Value, project: &mut ProjectState, undo: &mut UndoStack) -> Result<String> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .context("missing or non-string `path`")?;

    if !Path::new(path).is_file() {
        bail!("file does not exist: {path}");
    }

    let kind = match args.get("kind").and_then(Value::as_str) {
        Some("video") => MediaKind::Video,
        Some("audio") => MediaKind::Audio,
        Some("image") => MediaKind::Image,
        Some(other) => bail!("unknown media kind: {other:?}"),
        None => infer_kind(path).with_context(|| {
            format!("could not infer media kind from {path}; pass `kind` explicitly")
        })?,
    };

    undo.execute(Box::new(AddMediaCommand::new(path, kind)), project)?;

    let new_id = project.media().items.last().map(|m| m.id);
    Ok(
        json!({ "ok": true, "media_id": new_id.map(|id| id.to_string()).unwrap_or_default() })
            .to_string(),
    )
}

fn infer_kind(path: &str) -> Option<MediaKind> {
    // The name comes first: it is free, and it is right most of the
    // time. A phone's file picker hands over names like
    // "import-1759000000.bin", and refusing those was refusing
    // perfectly good videos.
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => Some(MediaKind::Video),
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" => Some(MediaKind::Audio),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Some(MediaKind::Image),
        _ => caprust_core::media::guess_kind(path),
    }
}

// â”€â”€ tests â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_lists_all_four_annotations() {
        // m8ven.ai and the OpenAI tool directory reject a tools/list response
        // in which any tool is missing any of the four hint booleans.
        let defs = definitions();
        let mut names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "add_clip_to_timeline",
                "add_media",
                "apply_preset",
                "export_settings",
                "export_status",
                "get_project_summary",
                "list_assets",
                "list_clips",
                "list_media",
                "list_recent_projects",
                "list_tracks",
                "move_clip",
                "new_project",
                "open_project",
                "preview_frame",
                "preview_status",
                "preview_transport",
                "redo",
                "remove_effect",
                "save_project",
                "set_clip_duration",
                "set_clip_fade",
                "set_clip_speed",
                "set_clip_volume",
                "set_export_setting",
                "set_transition",
                "split_clip",
                "start_export",
                "undo",
            ]
        );
        for def in &defs {
            let name = def["name"].as_str().unwrap();
            let ann = def
                .get("annotations")
                .unwrap_or_else(|| panic!("{name}: no annotations object"));
            for key in [
                "readOnlyHint",
                "destructiveHint",
                "idempotentHint",
                "openWorldHint",
            ] {
                assert!(
                    ann.get(key).and_then(Value::as_bool).is_some(),
                    "{name}: annotation `{key}` missing or not a boolean"
                );
            }
            let read_only = ann["readOnlyHint"].as_bool().unwrap();
            let destructive = ann["destructiveHint"].as_bool().unwrap();
            assert!(
                !(read_only && destructive),
                "{name}: readOnlyHint and destructiveHint cannot both be true"
            );
            assert_eq!(ann["openWorldHint"], false, "{name}: all tools are local");
        }
    }

    #[test]
    fn annotation_hints_match_tool_behavior() {
        let defs = definitions();
        let ann_of = |n: &str| -> Value {
            defs.iter()
                .find(|d| d["name"] == n)
                .unwrap_or_else(|| panic!("no tool {n}"))["annotations"]
                .clone()
        };
        // Read-only inspection tools.
        for n in [
            "get_project_summary",
            "list_tracks",
            "list_clips",
            "list_media",
            "list_assets",
            "list_recent_projects",
            "preview_status",
            "preview_frame",
            "export_settings",
            "export_status",
        ] {
            let a = ann_of(n);
            assert_eq!(a["readOnlyHint"], true, "{n}");
            assert_eq!(a["destructiveHint"], false, "{n}");
            assert_eq!(a["idempotentHint"], true, "{n}");
        }
        // Mutating tools.
        for n in [
            "move_clip",
            "split_clip",
            "remove_effect",
            "set_transition",
            "set_clip_volume",
            "set_clip_speed",
            "set_clip_fade",
            "set_clip_duration",
            "add_clip_to_timeline",
            "apply_preset",
            "undo",
            "redo",
            "save_project",
            "new_project",
            "add_media",
            "open_project",
            "set_export_setting",
            "start_export",
        ] {
            let a = ann_of(n);
            assert_eq!(a["readOnlyHint"], false, "{n}");
            assert_eq!(a["destructiveHint"], true, "{n}");
            assert_eq!(a["idempotentHint"], false, "{n}");
        }
        // Transport control: a side effect, but not destructive and not
        // repeatable in effect.
        let a = ann_of("preview_transport");
        assert_eq!(a["readOnlyHint"], false);
        assert_eq!(a["destructiveHint"], false);
        assert_eq!(a["idempotentHint"], false);
    }

    fn empty_project() -> ProjectState {
        let mut p = ProjectState::default();
        p.clear_tracks_for_test();
        p.clear_clips_for_test();
        p.clear_media_for_test();
        p
    }

    fn project_with_one_clip() -> (ProjectState, Uuid) {
        let mut p = ProjectState::default();
        let c = Clip::new_video("x.mp4", 0, 0, 1000);
        let id = c.id;
        p.add_clip_for_test(c);
        (p, id)
    }

    // â”€â”€ read-only â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

    #[test]
    fn summary_of_empty_project_is_zero_duration() {
        let p = empty_project();
        let s = get_project_summary(&p).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["total_duration_ms"], 0);
        assert_eq!(v["clip_count"], 0);
    }

    #[test]
    fn summary_reflects_default_tracks() {
        let p = ProjectState::default();
        let s = get_project_summary(&p).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["track_count"], p.tracks().len());
        assert!(!p.tracks().is_empty(), "default state has seed tracks");
    }

    #[test]
    fn list_tracks_empty_project() {
        let p = empty_project();
        let s = list_tracks(&p).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert!(v.as_array().unwrap().is_empty());
    }

    #[test]
    fn list_clips_empty_with_filter() {
        let p = empty_project();
        let s = list_clips(&p, &json!({ "track_index": 0 })).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert!(v.as_array().unwrap().is_empty());
    }

    #[test]
    fn list_media_empty_project() {
        let p = empty_project();
        let s = list_media(&p).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert!(v.as_array().unwrap().is_empty());
    }

    // â”€â”€ mutating â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

    #[test]
    fn move_clip_changes_start_and_undo_restores() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();

        move_clip(&json!({ "clip_id": id, "to_ms": 5000 }), &mut p, &mut u).unwrap();
        assert_eq!(p.clips()[0].start_time_ms, 5000);

        u.undo(&mut p).unwrap();
        assert_eq!(p.clips()[0].start_time_ms, 0);
    }

    #[test]
    fn set_clip_duration_extends_and_undo_restores() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let before = p.clips()[0].duration_ms;

        let out = set_clip_duration(
            &json!({ "clip_id": id, "duration_ms": before + 2000 }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert_eq!(p.clips()[0].duration_ms, before + 2000);
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap()["duration_ms"],
            before + 2000
        );

        u.undo(&mut p).unwrap();
        assert_eq!(p.clips()[0].duration_ms, before);
    }

    #[test]
    fn set_clip_duration_rejects_zero() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        assert!(
            set_clip_duration(&json!({ "clip_id": id, "duration_ms": 0 }), &mut p, &mut u,)
                .is_err()
        );
    }

    #[test]
    fn move_clip_with_track_change() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();

        move_clip(
            &json!({ "clip_id": id, "to_ms": 100, "to_track": 2 }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert_eq!(p.clips()[0].start_time_ms, 100);
        assert_eq!(p.clips()[0].track_index, 2);
    }

    #[test]
    fn move_clip_missing_arg_errors() {
        let (mut p, _) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err = move_clip(&json!({ "to_ms": 100 }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("clip_id"));
    }

    #[test]
    fn move_clip_unknown_clip_errors() {
        let (mut p, _) = project_with_one_clip();
        let mut u = UndoStack::new();
        let other = Uuid::new_v4();
        let err =
            move_clip(&json!({ "clip_id": other, "to_ms": 100 }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("no clip"));
    }

    #[test]
    fn split_clip_creates_two_and_undo_reverts() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();

        split_clip(&json!({ "clip_id": id, "at_ms": 500 }), &mut p, &mut u).unwrap();
        assert_eq!(p.clips().len(), 2);

        u.undo(&mut p).unwrap();
        assert_eq!(p.clips().len(), 1);
    }

    #[test]
    fn set_volume_validates_range() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err =
            set_clip_volume(&json!({ "clip_id": id, "db": 50.0 }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("out of range"));
    }

    #[test]
    fn set_volume_changes_db_and_undo() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let before = p.clips()[0].volume_db;

        set_clip_volume(&json!({ "clip_id": id, "db": -6.0 }), &mut p, &mut u).unwrap();
        assert_eq!(p.clips()[0].volume_db, -6.0);

        u.undo(&mut p).unwrap();
        assert_eq!(p.clips()[0].volume_db, before);
    }

    #[test]
    fn set_speed_validates_range() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err =
            set_clip_speed(&json!({ "clip_id": id, "speed": 0.01 }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("out of range"));
    }

    #[test]
    fn set_speed_changes_value() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        set_clip_speed(&json!({ "clip_id": id, "speed": 2.0 }), &mut p, &mut u).unwrap();
        assert_eq!(p.clips()[0].speed, 2.0);
    }

    #[test]
    fn set_fade_requires_at_least_one_arg() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err = set_clip_fade(&json!({ "clip_id": id }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("at least one"));
    }

    #[test]
    fn set_transition_rejects_bad_edge() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err = set_transition(
            &json!({ "clip_id": id, "edge": "left", "transition_id": null }),
            &mut p,
            &mut u,
        )
        .unwrap_err();
        assert!(err.to_string().contains("edge"));
    }

    /// Setting a transition with a length is the whole point of the
    /// `duration_ms` argument. Before it existed, `SetTransitionDurationCommand`
    /// was unreachable over MCP: a client could apply `diag_bl` and had
    /// no way to change how long it ran.
    #[test]
    fn set_transition_with_duration_moves_the_overlap() {
        let mut p = ProjectState::default();
        let a = Clip::new_video("a.mp4", 0, 0, 8000);
        let b = Clip::new_video("b.mp4", 0, 8000, 8000);
        let id = b.id;
        p.add_clip_for_test(a);
        p.add_clip_for_test(b);
        let mut u = UndoStack::new();

        let out = set_transition(
            &json!({
                "clip_id": id,
                "edge": "in",
                "transition_id": "fade",
                "duration_ms": 1000,
            }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let v: Value = serde_json::from_str(&out).unwrap();
        let clip = p.clips().iter().find(|c| c.id == id).unwrap();
        assert_eq!(clip.transition_duration_ms, 1000);
        // 8s clips: half of either is 4000, so 1000 is honoured whole.
        assert_eq!(clip.applied_xfade_shift_ms, 1000);
        assert_eq!(clip.start_time_ms, 7000, "b pulled 1000ms left of a");

        // The reply reports the stored value, so a client that draws
        // the overlap uses the same number the render will.
        assert_eq!(v["duration_ms"], 1000);
        assert_eq!(v["applied_shift_ms"], 1000);
        assert_eq!(v["start_time_ms"], 7000);
    }

    /// A length above half of either neighbouring clip is clamped, and
    /// the reply has to say so. A client that trusted its own input
    /// would draw an overlap the render never produces.
    #[test]
    fn set_transition_duration_reports_the_clamped_value() {
        let mut p = ProjectState::default();
        // 2s clips, so half is 1000ms.
        let a = Clip::new_video("a.mp4", 0, 0, 2000);
        let b = Clip::new_video("b.mp4", 0, 2000, 2000);
        let id = b.id;
        p.add_clip_for_test(a);
        p.add_clip_for_test(b);
        let mut u = UndoStack::new();

        let out = set_transition(
            &json!({ "clip_id": id, "edge": "in", "transition_id": "fade", "duration_ms": 1800 }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let v: Value = serde_json::from_str(&out).unwrap();
        // The field keeps what was asked for; the shift is what the
        // render actually applies.
        assert_eq!(v["duration_ms"], 1800, "the request is stored as sent");
        assert_eq!(
            v["applied_shift_ms"], 1000,
            "but the overlap is clamped to half the clip"
        );
        let clip = p.clips().iter().find(|c| c.id == id).unwrap();
        assert_eq!(clip.start_time_ms, 1000);
    }

    /// Clearing a transition must not write a duration. A stale length
    /// left behind is inherited by the next transition the user applies
    /// and silently changes it.
    #[test]
    fn clearing_a_transition_ignores_duration() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();

        set_transition(
            &json!({ "clip_id": id, "edge": "in", "transition_id": "fade", "duration_ms": 1200 }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let out = set_transition(
            &json!({
                "clip_id": id, "edge": "in", "transition_id": null,
                "duration_ms": 900,
            }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let clip = p.clips().iter().find(|c| c.id == id).unwrap();
        assert!(clip.transition_in.is_none());
        assert_eq!(
            clip.transition_duration_ms, 1200,
            "clearing leaves the old length alone rather than writing a new one"
        );
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["transition_id"].is_null());
    }

    #[test]
    fn remove_effect_reports_when_there_is_nothing_to_remove() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        let err = remove_effect(
            &json!({ "clip_id": id, "effect_id": "grain" }),
            &mut p,
            &mut u,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("list_clips"),
            "the message should point at the tool that lists what is applied: {err}"
        );
    }

    #[test]
    fn remove_effect_takes_one_off_and_leaves_the_rest() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": id, "kind": "effect", "preset_id": "grain" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        apply_preset(
            &json!({ "clip_id": id, "kind": "effect", "preset_id": "zoom_pulse" }),
            &mut p,
            &mut u,
        )
        .unwrap();

        remove_effect(
            &json!({ "clip_id": id, "effect_id": "grain" }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let clip = p.clips().iter().find(|c| c.id == id).unwrap();
        let ids: Vec<&str> = clip.effects.iter().map(|e| e.effect_id.as_str()).collect();
        assert_eq!(ids, vec!["zoom_pulse"]);
    }

    #[test]
    fn list_clips_reports_transition_duration_and_effects() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": id, "kind": "effect", "preset_id": "grain" }),
            &mut p,
            &mut u,
        )
        .unwrap();

        let out = list_clips(&p, &json!({})).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let first = &v[0];
        assert!(first.get("transition_duration_ms").is_some());
        assert!(first.get("applied_xfade_shift_ms").is_some());
        assert_eq!(first["effects"][0]["effect_id"], "grain");
    }

    #[test]
    fn undo_on_empty_stack_is_noop() {
        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let clips_before = p.clips().len();
        let tracks_before = p.tracks().len();
        // UndoStack::undo on an empty stack is a silent no-op, not an error.
        // Mutating tools are the only producers of stack entries, so this
        // path is only reachable when a client calls undo() before any
        // mutating call.
        let _ = do_undo(&mut p, &mut u);
        assert_eq!(p.clips().len(), clips_before);
        assert_eq!(p.tracks().len(), tracks_before);
    }

    #[test]
    fn redo_after_undo_restores_move() {
        let (mut p, id) = project_with_one_clip();
        let mut u = UndoStack::new();

        move_clip(&json!({ "clip_id": id, "to_ms": 900 }), &mut p, &mut u).unwrap();
        u.undo(&mut p).unwrap();
        assert_eq!(p.clips()[0].start_time_ms, 0);

        do_redo(&mut p, &mut u).unwrap();
        assert_eq!(p.clips()[0].start_time_ms, 900);
    }

    #[test]
    fn add_clip_rejects_unknown_media() {
        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let bogus = Uuid::new_v4();
        let err = add_clip_to_timeline(
            &json!({ "media_id": bogus, "track_index": 0, "start_ms": 0 }),
            &mut p,
            &mut u,
        )
        .unwrap_err();
        assert!(err.to_string().contains("no media"));
    }

    #[test]
    fn add_clip_rejects_out_of_bounds_track() {
        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let err = add_clip_to_timeline(
            &json!({ "media_id": Uuid::new_v4(), "track_index": 999, "start_ms": 0 }),
            &mut p,
            &mut u,
        )
        .unwrap_err();
        assert!(err.to_string().contains("out of bounds"));
    }

    #[test]
    fn unknown_tool_errors() {
        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let err = call(
            "nope",
            &json!({}),
            &mut p,
            &mut u,
            std::path::Path::new("x.caprust"),
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("unknown tool"));
    }

    #[test]
    fn add_media_rejects_missing_file() {
        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let err = add_media(
            &json!({ "path": "Z:/caprust_definitely_missing_xyz.mp4" }),
            &mut p,
            &mut u,
        )
        .unwrap_err();
        assert!(err.to_string().contains("does not exist"));
    }

    #[test]
    fn add_media_infers_video_kind_and_adds() {
        let tmp = std::env::temp_dir().join(format!("caprust_mcp_{}.mp4", Uuid::new_v4()));
        std::fs::write(&tmp, b"fake").unwrap();

        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let before = p.media().items.len();

        add_media(&json!({ "path": tmp.to_string_lossy() }), &mut p, &mut u).unwrap();
        assert_eq!(p.media().items.len(), before + 1);
        assert!(matches!(
            p.media().items.last().unwrap().kind,
            MediaKind::Video
        ));

        u.undo(&mut p).unwrap();
        assert_eq!(p.media().items.len(), before);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn add_media_unknown_extension_errors() {
        let tmp = std::env::temp_dir().join(format!("caprust_mcp_{}.qqq", Uuid::new_v4()));
        std::fs::write(&tmp, b"fake").unwrap();

        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        let err = add_media(&json!({ "path": tmp.to_string_lossy() }), &mut p, &mut u).unwrap_err();
        assert!(err.to_string().contains("could not infer"));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn add_media_explicit_kind_overrides_inference() {
        let tmp = std::env::temp_dir().join(format!("caprust_mcp_{}.bin", Uuid::new_v4()));
        std::fs::write(&tmp, b"fake").unwrap();

        let mut p = ProjectState::default();
        let mut u = UndoStack::new();
        add_media(
            &json!({ "path": tmp.to_string_lossy(), "kind": "audio" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert!(matches!(
            p.media().items.last().unwrap().kind,
            MediaKind::Audio
        ));
        let _ = std::fs::remove_file(&tmp);
    }

    // â”€â”€ presets â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

    #[test]
    fn list_assets_returns_all_three_tables() {
        let v: Value = serde_json::from_str(&list_assets().unwrap()).unwrap();
        use caprust_core::presets::{table, PresetKind};
        for (key, kind) in [
            ("transitions", PresetKind::Transition),
            ("effects", PresetKind::Effect),
            ("filters", PresetKind::Filter),
        ] {
            assert_eq!(
                v[key].as_array().unwrap().len(),
                table(kind).len(),
                "{key} length disagrees with the core table"
            );
        }
    }

    #[test]
    fn list_assets_ids_are_actually_applicable() {
        // The list is the only thing a phone shows the user. An id in
        // it that apply_preset then rejects is a dead row in the list.
        use caprust_core::presets::PresetKind;
        let v: Value = serde_json::from_str(&list_assets().unwrap()).unwrap();
        for (key, kind) in [
            ("transitions", PresetKind::Transition),
            ("effects", PresetKind::Effect),
            ("filters", PresetKind::Filter),
        ] {
            for id in v[key].as_array().unwrap() {
                let id = id.as_str().unwrap();
                let (mut p, clip) = project_with_one_clip();
                let mut u = UndoStack::new();
                apply_preset(
                    &json!({ "clip_id": clip, "kind": kind.as_str(), "preset_id": id }),
                    &mut p,
                    &mut u,
                )
                .unwrap_or_else(|e| panic!("listed {key} id `{id}` was rejected: {e}"));
            }
        }
    }

    #[test]
    fn apply_preset_rejects_an_id_from_the_wrong_table() {
        // "fade" is both a transition and a filter. Applying it as an
        // effect would reach build_one_effect, match no arm, and change
        // nothing while reporting ok.
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        let e = apply_preset(
            &json!({ "clip_id": clip, "kind": "effect", "preset_id": "fade" }),
            &mut p,
            &mut u,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("not a effect preset"), "{e}");
    }

    #[test]
    fn apply_preset_rejects_unknown_kind() {
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        assert!(apply_preset(
            &json!({ "clip_id": clip, "kind": "texture", "preset_id": "blur" }),
            &mut p,
            &mut u
        )
        .is_err());
    }

    #[test]
    fn transition_none_clears_rather_than_appends() {
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": clip, "kind": "transition", "preset_id": "fade" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert_eq!(p.clips()[0].transition_in.as_deref(), Some("fade"));

        apply_preset(
            &json!({ "clip_id": clip, "kind": "transition", "preset_id": "none" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert_eq!(p.clips()[0].transition_in, None);
    }

    #[test]
    fn effect_attaches_to_the_clip() {
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": clip, "kind": "effect", "preset_id": "vignette" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert!(p.clips()[0]
            .effects
            .iter()
            .any(|e| e.effect_id == "vignette"));
    }

    #[test]
    fn filter_uses_the_same_command_as_an_effect() {
        // Both go through AddEffectCommand on the desktop too; the
        // only difference is which table the id came from.
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": clip, "kind": "filter", "preset_id": "cinematic" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert!(p.clips()[0]
            .effects
            .iter()
            .any(|e| e.effect_id == "cinematic"));
    }

    #[test]
    fn transition_edge_out_is_honoured() {
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({
                "clip_id": clip, "kind": "transition",
                "preset_id": "wipe_l", "edge": "out"
            }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert_eq!(p.clips()[0].transition_out.as_deref(), Some("wipe_l"));
        assert_eq!(p.clips()[0].transition_in, None);
    }

    #[test]
    fn apply_preset_rejects_an_unknown_clip() {
        let mut p = empty_project();
        let mut u = UndoStack::new();
        assert!(apply_preset(
            &json!({ "clip_id": Uuid::new_v4(), "kind": "effect", "preset_id": "blur" }),
            &mut p,
            &mut u
        )
        .is_err());
    }

    #[test]
    fn apply_preset_is_undoable() {
        // A phone has no undo shortcut worth relying on, but the desktop
        // stack is shared, so a remote edit has to leave the same
        // trail a local one does.
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        apply_preset(
            &json!({ "clip_id": clip, "kind": "effect", "preset_id": "vignette" }),
            &mut p,
            &mut u,
        )
        .unwrap();
        assert!(p.clips()[0]
            .effects
            .iter()
            .any(|e| e.effect_id == "vignette"));
        do_undo(&mut p, &mut u).unwrap();
        assert!(p.clips()[0].effects.is_empty());
    }

    // â”€â”€ session / project switching â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

    #[test]
    fn new_project_resets_state_and_writes_the_file() {
        let (mut p, clip) = project_with_one_clip();
        let mut u = UndoStack::new();
        // A mutation first, so the undo stack has something to lose.
        set_clip_volume(&json!({ "clip_id": clip, "db": -6.0 }), &mut p, &mut u).unwrap();
        assert!(u.can_undo());
        let f = std::env::temp_dir().join(format!("caprust_{}.caprust", Uuid::new_v4()));
        let args = json!({
            "name": "Phone Edit",
            "aspect": "9:16",
            "base_resolution": 1080,
            "fps": 60,
            "path": f.to_string_lossy(),
        });
        let out = new_project(&args, &mut p, &mut u, Path::new("C:/unused.caprust")).unwrap();
        let out: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["name"], "Phone Edit");
        assert_eq!(out["aspect_ratio"], "Portrait9x16");
        assert_eq!(out["frame_rate"], "60 fps");
        // The in-memory project is the fresh one.
        assert_eq!(p.name, "Phone Edit");
        assert!(p.clips().is_empty(), "the old clips are gone");
        assert_eq!(p.aspect_ratio, AspectRatio::Portrait9x16);
        assert_eq!(p.base_resolution, 1080);
        assert_eq!(p.frame_rate, FrameRate::FPS60);
        // And it is on disk, loadable, with the folder convention the
        // desktop UI keeps in project_path.
        let loaded = project_io::load_project(&f).unwrap();
        assert_eq!(loaded.name, "Phone Edit");
        assert_eq!(
            p.project_path.as_deref(),
            f.parent()
                .map(|d| d.to_string_lossy().to_string())
                .as_deref()
        );
        // The undo history of the discarded project is gone too.
        assert!(!u.can_undo(), "new_project clears the undo stack");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn new_project_without_path_reuses_the_current_project_path() {
        let mut p = empty_project();
        p.name = "Old".into();
        let mut u = UndoStack::new();
        let f = std::env::temp_dir().join(format!("caprust_{}.caprust", Uuid::new_v4()));
        std::fs::write(&f, b"{}").unwrap();
        let out = new_project(&json!({ "name": "Reused" }), &mut p, &mut u, &f).unwrap();
        let out: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(out["path"].as_str().unwrap(), f.to_string_lossy());
        assert_eq!(p.name, "Reused");
        // Format fields were omitted, so the old project's values stay.
        assert_eq!(p.base_resolution, empty_project().base_resolution);
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn new_project_rejects_bad_input() {
        let mut p = empty_project();
        let mut u = UndoStack::new();
        let f = std::env::temp_dir().join(format!("caprust_{}.caprust", Uuid::new_v4()));
        assert!(new_project(&json!({ "name": "   " }), &mut p, &mut u, &f).is_err());
        assert!(new_project(&json!({}), &mut p, &mut u, &f).is_err());
        assert!(new_project(
            &json!({ "name": "x", "aspect": "wide" }),
            &mut p,
            &mut u,
            &f
        )
        .is_err());
        assert!(new_project(&json!({ "name": "x", "aspect": "0:9" }), &mut p, &mut u, &f).is_err());
        assert!(new_project(&json!({ "name": "x", "fps": 144 }), &mut p, &mut u, &f).is_err());
        // None of the failures touched the open project or wrote a file.
        assert_eq!(p.name, "Untitled");
        assert!(!f.exists());
    }

    #[test]
    fn parse_aspect_maps_presets_and_custom() {
        assert_eq!(parse_aspect("16:9").unwrap(), AspectRatio::Landscape16x9);
        assert_eq!(parse_aspect("9:16").unwrap(), AspectRatio::Portrait9x16);
        assert_eq!(parse_aspect("4:5").unwrap(), AspectRatio::Portrait4x5);
        assert_eq!(parse_aspect("1:1").unwrap(), AspectRatio::Square1x1);
        assert_eq!(parse_aspect("2:1").unwrap(), AspectRatio::Cinema2x1);
        assert_eq!(parse_aspect("21:9").unwrap(), AspectRatio::Widescreen21x9);
        assert_eq!(parse_aspect("3:4").unwrap(), AspectRatio::Custom(3, 4));
        assert!(parse_aspect("banana").is_err());
    }

    #[test]
    fn parse_fps_accepts_the_known_rates() {
        assert_eq!(parse_fps(30.0).unwrap(), FrameRate::FPS30);
        assert_eq!(parse_fps(29.97).unwrap(), FrameRate::FPS29_97);
        assert_eq!(parse_fps(24.0).unwrap(), FrameRate::FPS24);
        assert_eq!(parse_fps(25.0).unwrap(), FrameRate::FPS25);
        assert_eq!(parse_fps(60.0).unwrap(), FrameRate::FPS60);
        assert!(parse_fps(23.976).is_err());
    }

    /// Stand-in for the running app.
    struct FakeSession {
        items: Vec<caprust_core::recent::RecentProject>,
        opened: Option<String>,
        reject: Option<String>,
    }

    impl FakeSession {
        fn new() -> Self {
            Self {
                items: Vec::new(),
                opened: None,
                reject: None,
            }
        }

        fn with(name: &str, path: &str) -> Self {
            Self {
                items: vec![caprust_core::recent::RecentProject {
                    path: path.into(),
                    name: name.into(),
                    duration_ms: 1500,
                    last_opened: 1_700_000_000,
                    clip_count: 4,
                    base_resolution: 1080,
                    frame_rate_label: "30.00".into(),
                    first_media_id: None,
                }],
                opened: None,
                reject: None,
            }
        }
    }

    impl crate::server::SessionControl for FakeSession {
        fn recent(&self) -> Vec<caprust_core::recent::RecentProject> {
            self.items.clone()
        }
        fn request_open(&mut self, path: &std::path::Path) -> Result<(), String> {
            if let Some(why) = &self.reject {
                return Err(why.clone());
            }
            self.opened = Some(path.to_string_lossy().to_string());
            Ok(())
        }
        fn request_export(&mut self, _destination: &str) -> Result<(), String> {
            Err("this fake cannot export".into())
        }
    }

    #[test]
    fn list_recent_projects_returns_name_and_path() {
        let mut s = FakeSession::with("My Cut", "C:/p/MyCut.caprust");
        let v: Value = serde_json::from_str(&list_recent_projects(Some(&mut s)).unwrap()).unwrap();
        let first = &v["projects"][0];
        assert_eq!(first["name"], "My Cut");
        // The path is what open_project takes. Sending an index instead
        // would break the moment the list re-sorts, which opening does.
        assert_eq!(first["path"], "C:/p/MyCut.caprust");
    }

    #[test]
    fn open_project_asks_the_host_to_load() {
        let mut s = FakeSession::new();
        let f = std::env::temp_dir().join(format!("caprust_{}.caprust", Uuid::new_v4()));
        std::fs::write(&f, b"{}").unwrap();
        let args = json!({ "path": f.to_string_lossy() });
        open_project(&args, Some(&mut s)).unwrap();
        assert_eq!(s.opened.as_deref(), Some(f.to_string_lossy().as_ref()));
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn open_project_surfaces_the_hosts_own_error() {
        // The host knows things the tool does not: unsaved changes,
        // locked media. Replacing its message with a generic one would
        // hide the only useful part.
        let mut s = FakeSession::new();
        s.reject = Some("unsaved changes on the open project".into());
        let f = std::env::temp_dir().join(format!("caprust_{}.caprust", Uuid::new_v4()));
        std::fs::write(&f, b"{}").unwrap();
        let args = json!({ "path": f.to_string_lossy() });
        let e = open_project(&args, Some(&mut s)).unwrap_err().to_string();
        assert!(e.contains("unsaved changes"), "{e}");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn open_project_rejects_a_path_that_is_not_there() {
        let mut s = FakeSession::new();
        let args = json!({ "path": "Z:/caprust_missing_xyz.caprust" });
        assert!(open_project(&args, Some(&mut s)).is_err());
        assert!(s.opened.is_none(), "a bad path must not reach the host");
    }

    #[test]
    fn open_project_rejects_a_non_project_extension() {
        let mut s = FakeSession::new();
        let f = std::env::temp_dir().join(format!("caprust_{}.mp4", Uuid::new_v4()));
        std::fs::write(&f, b"x").unwrap();
        let args = json!({ "path": f.to_string_lossy() });
        assert!(open_project(&args, Some(&mut s)).is_err());
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn session_tools_say_so_when_there_is_no_session() {
        // The standalone binary is pinned to one file. A clear message
        // beats a silently ignored call that reports ok.
        assert!(list_recent_projects(None).is_err());
        let args = json!({ "path": "x.caprust" });
        let e = open_project(&args, None).unwrap_err().to_string();
        assert!(e.contains("pinned"), "{e}");
    }
}
