use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process;

use creature_studio::{
    compile_creature, compile_creature_with_options, export_model_blueprint, CreatureSpec,
};
use serde::{Deserialize, Serialize};

fn resolve_crate_dir() -> PathBuf {
    let local = PathBuf::from("creature-studio");
    if local.join("data").is_dir() && local.join("web").is_dir() {
        return local;
    }
    let cwd = PathBuf::from(".");
    if cwd.join("data").is_dir() && cwd.join("web").is_dir() {
        return cwd;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn load_all_presets(data_dir: &Path) -> Result<Vec<CreatureSpec>, String> {
    let presets_dir = data_dir.join("presets");
    let mut paths: Vec<PathBuf> = fs::read_dir(&presets_dir)
        .map_err(|e| format!("Failed to read {}: {e}", presets_dir.display()))?
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut presets = Vec::with_capacity(paths.len());
    for path in paths {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let spec: CreatureSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
        presets.push(spec);
    }
    Ok(presets)
}

#[derive(Serialize)]
struct DumpedPreset {
    spec: CreatureSpec,
    rig: creature_studio::CompiledRig,
}

#[derive(Serialize)]
struct DumpedBundle {
    presets: Vec<DumpedPreset>,
}

fn dump_compiled(data_dir: &Path, out_path: &Path) -> Result<(), String> {
    let presets = load_all_presets(data_dir)?;
    let mut items = Vec::with_capacity(presets.len());
    for spec in presets {
        let rig = compile_creature(&spec)?;
        items.push(DumpedPreset { spec, rig });
    }
    let bundle = DumpedBundle { presets: items };
    let json = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("Failed to serialize compiled bundle: {e}"))?;
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
    }
    fs::write(out_path, json)
        .map_err(|e| format!("Failed to write {}: {e}", out_path.display()))?;
    Ok(())
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 256 * 1024 {
            return None;
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_str.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_path = parts.next()?.split('?').next()?.to_string();

    let mut content_length: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);

    Some((method, raw_path, body))
}

fn send_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn send_json_error(stream: &mut TcpStream, status: &str, msg: &str) {
    let payload = serde_json::json!({ "error": msg }).to_string();
    send_response(
        stream,
        status,
        "application/json; charset=utf-8",
        payload.as_bytes(),
    );
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn safe_web_path(web_dir: &Path, url_path: &str) -> Option<PathBuf> {
    let rel = if url_path == "/" {
        "index.html"
    } else {
        url_path.trim_start_matches('/')
    };
    let mut out = web_dir.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(c) => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CompileRequest {
    WithOptions {
        spec: CreatureSpec,
        mesh_resolution: Option<u32>,
    },
    Direct(CreatureSpec),
}

fn handle_client(mut stream: TcpStream, data_dir: &Path, web_dir: &Path) {
    let Some((method, path, body)) = read_http_request(&mut stream) else {
        return;
    };

    match (method.as_str(), path.as_str()) {
        ("GET", "/api/presets") => match load_all_presets(data_dir) {
            Ok(presets) => {
                let json = serde_json::to_string(&presets).unwrap_or_else(|_| "[]".to_string());
                send_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Err(e) => send_json_error(&mut stream, "500 Internal Server Error", &e),
        },
        ("GET", "/api/limb-templates") => {
            serve_data_file(&mut stream, &data_dir.join("limb_templates.json"));
        }
        ("GET", "/api/attacks") => {
            serve_data_file(&mut stream, &data_dir.join("attacks.json"));
        }
        ("GET", "/api/weapons") => {
            serve_data_file(&mut stream, &data_dir.join("weapons.json"));
        }
        ("POST", "/api/compile") => match serde_json::from_slice::<CompileRequest>(&body) {
            Ok(req) => {
                let (spec, res) = match req {
                    CompileRequest::WithOptions {
                        spec,
                        mesh_resolution,
                    } => (spec, mesh_resolution.unwrap_or(48)),
                    CompileRequest::Direct(spec) => (spec, 48),
                };
                match compile_creature_with_options(&spec, res) {
                    Ok(rig) => {
                        let json = serde_json::to_string(&rig).unwrap_or_default();
                        send_response(
                            &mut stream,
                            "200 OK",
                            "application/json; charset=utf-8",
                            json.as_bytes(),
                        );
                    }
                    Err(e) => send_json_error(&mut stream, "400 Bad Request", &e),
                }
            }
            Err(e) => send_json_error(
                &mut stream,
                "400 Bad Request",
                &format!("Invalid JSON: {e}"),
            ),
        },
        ("POST", "/api/export-blueprint") => match serde_json::from_slice::<CreatureSpec>(&body) {
            Ok(spec) => match compile_creature(&spec) {
                Ok(rig) => {
                    let bp = export_model_blueprint(&rig);
                    let json = serde_json::to_string_pretty(&bp).unwrap_or_default();
                    send_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(e) => send_json_error(&mut stream, "400 Bad Request", &e),
            },
            Err(e) => send_json_error(
                &mut stream,
                "400 Bad Request",
                &format!("Invalid JSON: {e}"),
            ),
        },
        ("GET", _) => {
            if let Some(file_path) = safe_web_path(web_dir, &path) {
                if let Ok(bytes) = fs::read(&file_path) {
                    send_response(&mut stream, "200 OK", content_type_for(&file_path), &bytes);
                    return;
                }
            }
            send_json_error(&mut stream, "404 Not Found", "Not found");
        }
        _ => send_json_error(&mut stream, "405 Method Not Allowed", "Method not allowed"),
    }
}

fn serve_data_file(stream: &mut TcpStream, path: &Path) {
    match fs::read(path) {
        Ok(bytes) => send_response(stream, "200 OK", "application/json; charset=utf-8", &bytes),
        Err(e) => send_json_error(
            stream,
            "500 Internal Server Error",
            &format!("Failed to read {}: {e}", path.display()),
        ),
    }
}

fn main() {
    let mut port: u16 = 8770;
    let mut dump_path: Option<PathBuf> = None;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                if let Some(val) = args.get(i + 1) {
                    port = val.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --port value: {val}");
                        process::exit(1);
                    });
                    i += 1;
                }
            }
            "--dump-compiled" => {
                if let Some(val) = args.get(i + 1) {
                    dump_path = Some(PathBuf::from(val));
                    i += 1;
                }
            }
            other => {
                eprintln!("Unknown argument: {other}");
                eprintln!("Usage: creature-studio [--port <u16>] [--dump-compiled <path>]");
                process::exit(1);
            }
        }
        i += 1;
    }

    let base_dir = resolve_crate_dir();
    let data_dir = base_dir.join("data");
    let web_dir = base_dir.join("web");

    if let Some(out) = dump_path {
        if let Err(e) = dump_compiled(&data_dir, &out) {
            eprintln!("Dump failed: {e}");
            process::exit(1);
        }
        println!("Compiled all presets to {}", out.display());
        return;
    }

    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).unwrap_or_else(|e| {
        eprintln!("Failed to bind {addr}: {e}");
        process::exit(1);
    });
    println!("Creature Studio listening on http://{addr}");

    for stream in listener.incoming().flatten() {
        let d = data_dir.clone();
        let w = web_dir.clone();
        std::thread::spawn(move || handle_client(stream, &d, &w));
    }
}
