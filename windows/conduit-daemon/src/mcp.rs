//! Built-in stdio Model Context Protocol (MCP) server for Conduit.
//!
//! Runs as `conduit-daemon mcp` and talks exclusively to the already-running resident
//! `conduit-daemon` over the local Windows named pipe (`\\.\pipe\Conduit.Send.v1`).
//! Standard output is reserved strictly for newline-delimited JSON-RPC 2.0 messages;
//! all diagnostics go to stderr.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio::sync::mpsc;

use crate::{control, handoff};

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

/// Runs the stdio JSON-RPC 2.0 MCP loop until stdin reaches EOF.
pub async fn run(dir: PathBuf) -> Result<()> {
    let (line_tx, mut line_rx) = mpsc::channel::<String>(32);
    std::thread::Builder::new()
        .name("conduit-mcp-stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let mut reader = stdin.lock();
            let mut buf = String::new();
            loop {
                buf.clear();
                match reader.read_line(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = buf.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if line_tx.blocking_send(trimmed.to_owned()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .context("starting MCP stdin reader")?;

    let mut stdout = std::io::stdout();
    while let Some(line) = line_rx.recv().await {
        if let Some(response) = handle_line(&dir, &line).await {
            let serialized = serde_json::to_string(&response)?;
            writeln!(stdout, "{serialized}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

/// Processes one JSON-RPC 2.0 line and returns an optional response object.
/// Notifications (messages without an `id` field) return `None`.
pub async fn handle_line(dir: &Path, raw: &str) -> Option<Value> {
    let msg: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => {
            return Some(json_rpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {err}"),
            ));
        }
    };

    let id = msg.get("id").cloned();
    let method = match msg.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => {
            return id.map(|id| json_rpc_error(id, -32600, "Invalid Request: missing method"));
        }
    };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);

    // JSON-RPC notifications have no id and must not receive a response.
    if id.is_none() {
        return None;
    }
    let id = id.unwrap();

    let response = match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            json_rpc_ok(
                id,
                json!({
                    "protocolVersion": requested,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "conduit",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
        }
        "ping" => json_rpc_ok(id, json!({})),
        "tools/list" => json_rpc_ok(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(json_rpc_error(
                    id,
                    -32602,
                    "Invalid params: missing tool name",
                ));
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(dir, name, &arguments).await {
                Ok(value) => json_rpc_ok(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                        }],
                        "isError": false
                    }),
                ),
                Err(err) => json_rpc_ok(
                    id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": format!("Error: {err:#}")
                        }],
                        "isError": true
                    }),
                ),
            }
        }
        other => json_rpc_error(id, -32601, &format!("Method not found: {other}")),
    };
    Some(response)
}

fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn json_rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "conduit_status",
            "description": "Inspect live Conduit daemon status, all paired and connected devices (phones/PCs), active transport path (lan/relay/iroh), relay server, recent transfers, and offline queue count.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "conduit_send_file",
            "description": "Send a local file or folder from this Windows PC to a paired Conduit device using resumable SHA-256-verified transfer over LAN or self-hosted relay. Target can be a device name (e.g. 'OnePlus 12', 'oneplus', 'redmi') or exact device id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute Windows path to the local file or folder to send."
                    },
                    "to": {
                        "type": "string",
                        "description": "Optional target device name, unique substring, or exact device_id. Defaults to the currently selected peer."
                    },
                    "no_queue": {
                        "type": "boolean",
                        "description": "If true, fail immediately when the peer is offline instead of queuing for later delivery. Default: false."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "conduit_install_apk",
            "description": "Transfer an Android APK to a paired phone over Conduit's resumable SHA-256-verified channel and install it on demand via Zygisk-Sui/Shizuku or root su (with optional local ADB pm install fallback if adb_serial is provided).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "apk_path": {
                        "type": "string",
                        "description": "Absolute Windows path to the .apk file."
                    },
                    "to": {
                        "type": "string",
                        "description": "Optional target phone name, unique substring (e.g. 'oneplus', 'redmi'), or exact device_id. Defaults to the selected connected phone."
                    },
                    "adb_serial": {
                        "type": "string",
                        "description": "Optional ADB device serial (e.g. '100.92.245.69:5555' or USB serial) used only as a fallback for 1-line remote 'pm install -r' if on-device Sui/Shizuku/root install is unavailable."
                    }
                },
                "required": ["apk_path"],
                "additionalProperties": false
            }
        },
        {
            "name": "conduit_task_notify",
            "description": "Push a task or coding-agent notification directly to a paired phone over the live encrypted Conduit session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Short notification title."
                    },
                    "body": {
                        "type": "string",
                        "description": "Optional notification body text."
                    },
                    "to": {
                        "type": "string",
                        "description": "Optional target phone name, unique substring, or device_id."
                    },
                    "source": {
                        "type": "string",
                        "description": "Optional source label (e.g. 'Executor', 'CI', 'Codex'). Default: 'Executor'."
                    },
                    "tag": {
                        "type": "string",
                        "description": "Optional grouping/replacement tag."
                    },
                    "url": {
                        "type": "string",
                        "description": "Optional http/https URL to open when tapping the notification."
                    },
                    "urgent": {
                        "type": "boolean",
                        "description": "If true, deliver with urgent priority. Default: false."
                    }
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "conduit_share_url",
            "description": "Send a web URL directly to a paired phone to open or hand off, optionally attaching a video timestamp.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "http or https URL to send."
                    },
                    "title": {
                        "type": "string",
                        "description": "Optional display title."
                    },
                    "to": {
                        "type": "string",
                        "description": "Optional target phone name, unique substring, or device_id."
                    },
                    "at": {
                        "type": "string",
                        "description": "Optional video timestamp (e.g. '1:23' or seconds) to attach."
                    }
                },
                "required": ["url"],
                "additionalProperties": false
            }
        },
        {
            "name": "conduit_ring",
            "description": "Ring a paired phone (Find My Device) or stop an active ring.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "to": {
                        "type": "string",
                        "description": "Optional target phone name, unique substring, or device_id."
                    },
                    "stop": {
                        "type": "boolean",
                        "description": "If true, stop ringing instead of starting. Default: false."
                    },
                    "duration_secs": {
                        "type": "integer",
                        "description": "Ring duration in seconds (default: 30)."
                    },
                    "reason": {
                        "type": "string",
                        "description": "Optional short reason displayed on the phone."
                    }
                },
                "additionalProperties": false
            }
        }
    ])
}

async fn call_tool(dir: &Path, name: &str, args: &Value) -> Result<Value> {
    match name {
        "conduit_status" => Ok(control::query_status(dir).await),
        "conduit_send_file" => {
            let raw_path = args
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context("missing required argument: path")?;
            let to = args
                .get("to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let no_queue = args
                .get("no_queue")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            let started = Instant::now();
            let src = PathBuf::from(raw_path);
            let (sha256, size_bytes) = if src.is_file() {
                let (h, sz) = control::sha256_file_hex(&src)?;
                (Some(h), Some(sz))
            } else {
                (None, None)
            };
            let resolved_peer = match to {
                Some(q) => Some(control::resolve_peer_info(dir, q)?),
                None => control::default_peer_info(dir),
            };
            let sent_path = control::queue_to_progress_opts(to, &src, no_queue, |_, _| {}).await?;
            let filename = sent_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(json!({
                "ok": true,
                "peer_id": resolved_peer.as_ref().map(|p| p.id.as_str()),
                "peer_name": resolved_peer.as_ref().map(|p| p.name.as_str()),
                "path": sent_path.display().to_string(),
                "filename": filename,
                "size_bytes": size_bytes,
                "sha256": sha256,
                "elapsed_ms": started.elapsed().as_millis() as u64
            }))
        }
        "conduit_install_apk" => {
            let raw_path = args
                .get("apk_path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context("missing required argument: apk_path")?;
            let to = args
                .get("to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let adb_serial = args
                .get("adb_serial")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            control::send_and_install_apk(dir, to, Path::new(raw_path), adb_serial).await
        }
        "conduit_task_notify" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            let body = args
                .get("body")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            if title.is_empty() && body.is_empty() {
                anyhow::bail!("missing required argument: title");
            }
            let to = args
                .get("to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Executor")
                .to_owned();
            let tag = args
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let url = args
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let urgent = args.get("urgent").and_then(Value::as_bool).unwrap_or(false);
            let req = control::TaskNotifyRequest {
                to: to.clone(),
                source,
                title,
                body,
                tag,
                url,
                urgent,
            };
            control::task_notify(&req).await?;
            Ok(json!({
                "ok": true,
                "to": to,
                "title": req.title
            }))
        }
        "conduit_share_url" => {
            let raw_url = args
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context("missing required argument: url")?;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let to = args
                .get("to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let at = args
                .get("at")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let final_url = if let Some(ts) = at {
                handoff::attach_timestamp(raw_url, ts)?
            } else {
                handoff::validate_url(raw_url)?
            };
            let enriched_title = handoff::enrich_title(&final_url, title);
            control::share_url(to, &final_url, &enriched_title).await?;
            Ok(json!({
                "ok": true,
                "url": final_url,
                "title": enriched_title,
                "to": to
            }))
        }
        "conduit_ring" => {
            let to = args
                .get("to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let stop = args.get("stop").and_then(Value::as_bool).unwrap_or(false);
            let duration_secs = args
                .get("duration_secs")
                .and_then(Value::as_u64)
                .unwrap_or(30)
                .clamp(1, 300) as u32;
            let reason = args
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default();
            control::ring_device(to, stop, duration_secs, reason).await?;
            Ok(json!({
                "ok": true,
                "to": to,
                "stop": stop,
                "duration_secs": duration_secs
            }))
        }
        other => anyhow::bail!("unknown tool: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn initialize_and_tools_list_return_valid_json_rpc() {
        let dir = std::env::temp_dir();
        let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#;
        let init_res = handle_line(&dir, init_req).await.expect("response");
        assert_eq!(init_res["jsonrpc"], "2.0");
        assert_eq!(init_res["id"], 1);
        assert_eq!(init_res["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init_res["result"]["serverInfo"]["name"], "conduit");

        // Notification must not emit a response.
        let notif = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert!(handle_line(&dir, notif).await.is_none());

        let list_req = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let list_res = handle_line(&dir, list_req).await.expect("response");
        let tools = list_res["result"]["tools"].as_array().expect("tools array");
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(names.contains(&"conduit_status"));
        assert!(names.contains(&"conduit_send_file"));
        assert!(names.contains(&"conduit_install_apk"));
        assert!(names.contains(&"conduit_task_notify"));
        assert!(names.contains(&"conduit_share_url"));
        assert!(names.contains(&"conduit_ring"));
    }

    #[tokio::test]
    async fn unknown_method_and_parse_error_return_json_rpc_errors() {
        let dir = std::env::temp_dir();
        let bad = handle_line(&dir, "{not-json").await.expect("error");
        assert_eq!(bad["error"]["code"], -32700);

        let unknown = handle_line(&dir, r#"{"jsonrpc":"2.0","id":9,"method":"foo/bar"}"#)
            .await
            .expect("error");
        assert_eq!(unknown["id"], 9);
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
