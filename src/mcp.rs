use serde_json::{Value, json};

pub fn rpc(
    request: &Value,
    mut execute: impl FnMut(&str, &Value) -> Result<Value, String>,
) -> Option<Value> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let response = |result| json!({"jsonrpc":"2.0","id":id,"result":result});
    let error =
        |code, message| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
    if request["jsonrpc"] != "2.0"
        || !request["method"].is_string()
        || !(id.is_null() || id.is_string() || id.is_number())
    {
        return Some(error(-32600, "Invalid Request"));
    }
    request.get("id")?;
    let result = match request["method"].as_str().unwrap() {
        "initialize" => {
            let version = match request["params"]["protocolVersion"].as_str() {
                Some(version @ ("2025-11-25" | "2025-06-18" | "2025-03-26")) => version,
                _ => "2025-11-25",
            };
            json!({"protocolVersion":version,"capabilities":{"tools":{}},
                "serverInfo":{"name":"agentic-daw","version":env!("CARGO_PKG_VERSION")},
                "instructions":"Inspect the shared project first. Positions and durations are in beats, zero-based. The browser handles audible transport after its first manual Play."})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let Some(name) = request["params"]["name"].as_str() else {
                return Some(error(-32602, "Missing tool name"));
            };
            if !tools().iter().any(|tool| tool["name"] == name) {
                return Some(error(-32602, "Unknown tool"));
            }
            let empty = json!({});
            let args = request["params"].get("arguments").unwrap_or(&empty);
            match execute(name, args) {
                Ok(value) => json!({"content":[{"type":"text","text":value.to_string()}],
                    "structuredContent":value,"isError":false}),
                Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
            }
        }
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(response(result))
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}

fn tools() -> Vec<Value> {
    let instrument = json!({"type":"string","enum":["sine","triangle","square","audio"]});
    let notes = json!({"type":"array","maxItems":512,"items":{"type":"object",
        "properties":{"pitch":{"type":"integer","minimum":0,"maximum":127},
            "start":{"type":"number","minimum":0},"length":{"type":"number","minimum":0.01},
            "velocity":{"type":"number","minimum":0,"maximum":1}},
        "required":["pitch","start","length","velocity"],"additionalProperties":false}});
    vec![
        tool(
            "new_project",
            "Start an empty arrangement. Undo restores the previous project.",
            json!({}),
            &[],
        ),
        tool(
            "load_demo",
            "Replace the arrangement with the built-in musical demo. Undo restores the previous project.",
            json!({}),
            &[],
        ),
        tool(
            "get_project",
            "Read arrangement, notes, mixer, transport and revision.",
            json!({}),
            &[],
        ),
        tool(
            "set_project",
            "Set the project title or tempo.",
            json!({
            "title":{"type":"string"},"bpm":{"type":"number","minimum":40,"maximum":240}}),
            &[],
        ),
        tool(
            "add_track",
            "Create an audio or musical instrument track.",
            json!({
            "name":{"type":"string"},"instrument":instrument}),
            &["name", "instrument"],
        ),
        tool(
            "set_track",
            "Edit mixer or instrument settings on a track.",
            json!({
            "track_id":{"type":"integer"},"name":{"type":"string"},"instrument":instrument,
            "gain":{"type":"number","minimum":0,"maximum":1.5},
            "pan":{"type":"number","minimum":-1,"maximum":1},
            "mute":{"type":"boolean"},"solo":{"type":"boolean"}}),
            &["track_id"],
        ),
        tool(
            "remove_track",
            "Remove a track and its clips. Undo restores them.",
            json!({
            "track_id":{"type":"integer"}}),
            &["track_id"],
        ),
        tool(
            "add_clip",
            "Create a musical clip with optional notes. Note start is relative to the clip.",
            json!({
            "track_id":{"type":"integer"},"name":{"type":"string"},"start":{"type":"number"},
            "length":{"type":"number"},"notes":notes}),
            &["track_id", "name", "start", "length"],
        ),
        tool(
            "import_wav",
            "Import base64-encoded PCM or float WAV into an audio track.",
            json!({
            "track_id":{"type":"integer"},"name":{"type":"string"},"start":{"type":"number"},
            "wav":{"type":"string","contentEncoding":"base64"}}),
            &["track_id", "name", "start", "wav"],
        ),
        tool(
            "set_clip",
            "Rename, move, or resize a clip. Audio resize trims the end or pads with silence.",
            json!({
            "clip_id":{"type":"integer"},"name":{"type":"string"},"track_id":{"type":"integer"},
            "start":{"type":"number"},"length":{"type":"number"}}),
            &["clip_id"],
        ),
        tool(
            "set_notes",
            "Replace a musical clip’s notes. Pitches are MIDI numbers.",
            json!({
            "clip_id":{"type":"integer"},"notes":notes,"expected_revision":{"type":"integer","minimum":0}}),
            &["clip_id", "notes"],
        ),
        tool(
            "duplicate_clip",
            "Duplicate a clip at its end or at the provided beat.",
            json!({
            "clip_id":{"type":"integer"},"start":{"type":"number"}}),
            &["clip_id"],
        ),
        tool(
            "remove_clip",
            "Remove a clip. Undo restores it.",
            json!({"clip_id":{"type":"integer"}}),
            &["clip_id"],
        ),
        tool(
            "transport",
            "Set requested play state, position in beats, or whole-project loop.",
            json!({
            "playing":{"type":"boolean"},"beat":{"type":"number"},"looping":{"type":"boolean"}}),
            &[],
        ),
        tool(
            "undo",
            "Undo the last arrangement or mixer change.",
            json!({}),
            &[],
        ),
        tool("redo", "Redo the last undone change.", json!({}), &[]),
        tool(
            "save_project",
            "Get a local download URL for the portable project, including its audio media.",
            json!({}),
            &[],
        ),
        tool(
            "export_wav",
            "Get the local WAV download URL for the current project revision.",
            json!({}),
            &[],
        ),
    ]
}
