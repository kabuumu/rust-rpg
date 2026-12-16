use forge_anim::generate_clips_with_config;
use forge_export::export_glb;
use forge_geom::{build_creature_with_config, build_item_with_config};
use forge_schema::{load_forge_config, parse_creature_toml, parse_item_toml, resolve_creature};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Response, Server};

#[derive(Serialize)]
struct ManifestEntry {
    id: String,
    kind: String,
    path: String,
    tris: usize,
    height: f32,
}

#[derive(Serialize)]
struct Manifest {
    assets: Vec<ManifestEntry>,
}

fn main() {
    if let Err(e) = run() {
        eprintln!("forge error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return Ok(());
    }

    match args[0].as_str() {
        "build" => {
            let recipes_dir = flag_value(&args[1..], "--recipes").unwrap_or_else(|| "recipes".into());
            let out_dir = flag_value(&args[1..], "--out").unwrap_or_else(|| "dist".into());
            cmd_build(Path::new(&recipes_dir), Path::new(&out_dir))?;
        }
        "serve" => {
            let port: u16 = flag_value(&args[1..], "--port")
                .unwrap_or_else(|| "8765".into())
                .parse()
                .map_err(|_| "invalid --port".to_string())?;
            let dist_dir = flag_value(&args[1..], "--dist").unwrap_or_else(|| "dist".into());
            let viewer_dir = flag_value(&args[1..], "--viewer").unwrap_or_else(|| "viewer".into());
            cmd_serve(port, Path::new(&dist_dir), Path::new(&viewer_dir))?;
        }
        _ => {
            print_usage();
        }
    }
    Ok(())
}

fn print_usage() {
    println!("forge build [--recipes recipes] [--out dist]");
    println!("forge serve [--port 8765] [--dist dist] [--viewer viewer]");
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].clone())
}

fn collect_toml_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("toml") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn cmd_build(recipes_dir: &Path, out_dir: &Path) -> Result<(), String> {
    let cfg = load_forge_config(recipes_dir).map_err(|e| format!("config: {e}"))?;
    let creatures_out = out_dir.join("creatures");
    let items_out = out_dir.join("items");
    fs::create_dir_all(&creatures_out).map_err(|e| e.to_string())?;
    fs::create_dir_all(&items_out).map_err(|e| e.to_string())?;

    let mut manifest_entries = Vec::new();

    for path in collect_toml_files(&recipes_dir.join("creatures"))? {
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let spec = parse_creature_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let resolved = resolve_creature(&spec).map_err(|e| format!("{}: {e}", path.display()))?;
        let compiled =
            build_creature_with_config(&spec, &cfg).map_err(|e| format!("{}: {e}", path.display()))?;
        let clips = generate_clips_with_config(&resolved, &compiled, &cfg);
        let glb = export_glb(&compiled, &clips).map_err(|e| format!("{}: {e}", path.display()))?;

        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let out_path = creatures_out.join(format!("{stem}.glb"));
        fs::write(&out_path, &glb).map_err(|e| e.to_string())?;

        let clip_summary: Vec<String> = clips
            .iter()
            .map(|c| format!("{}:{}f", c.name, c.frame_count))
            .collect();
        println!(
            "built creature {:<20} -> {} | tris: {:>4} (base {:>3} + armour {:>3}) | height: {:.3} | min_y: {:.4} | clips: [{}]",
            stem,
            out_path.display(),
            compiled.tri_count,
            compiled.base_tri_count,
            compiled.armour_tri_count,
            compiled.height(),
            compiled.min_y,
            clip_summary.join(", ")
        );

        manifest_entries.push(ManifestEntry {
            id: stem.clone(),
            kind: "creature".to_string(),
            path: format!("/dist/creatures/{stem}.glb"),
            tris: compiled.tri_count,
            height: compiled.height(),
        });
    }

    for path in collect_toml_files(&recipes_dir.join("items"))? {
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let spec = parse_item_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let compiled =
            build_item_with_config(&spec, &cfg).map_err(|e| format!("{}: {e}", path.display()))?;
        let glb = export_glb(&compiled, &[]).map_err(|e| format!("{}: {e}", path.display()))?;

        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let out_path = items_out.join(format!("{stem}.glb"));
        fs::write(&out_path, &glb).map_err(|e| e.to_string())?;

        println!(
            "built item     {:<20} -> {} | tris: {:>4} | height: {:.3} | min_y: {:.4}",
            stem,
            out_path.display(),
            compiled.tri_count,
            compiled.height(),
            compiled.min_y
        );

        manifest_entries.push(ManifestEntry {
            id: stem.clone(),
            kind: "item".to_string(),
            path: format!("/dist/items/{stem}.glb"),
            tris: compiled.tri_count,
            height: compiled.height(),
        });
    }

    let manifest = Manifest {
        assets: manifest_entries,
    };
    let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("manifest.json"), manifest_json).map_err(|e| e.to_string())?;
    Ok(())
}

fn cmd_serve(port: u16, dist_dir: &Path, viewer_dir: &Path) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let server = Server::http(&addr).map_err(|e| format!("bind {addr}: {e}"))?;
    println!("asset-forge viewer serving at http://{addr}/");

    for request in server.incoming_requests() {
        let raw_url = request.url();
        let url_path = raw_url.split('?').next().unwrap_or("/");

        if url_path == "/api/manifest" {
            let manifest_path = dist_dir.join("manifest.json");
            let body = fs::read_to_string(&manifest_path)
                .unwrap_or_else(|_| "{\"assets\":[]}".to_string());
            let mut resp = Response::from_string(body);
            resp.add_header(Header::from_bytes("Content-Type", "application/json").unwrap());
            let _ = request.respond(resp);
            continue;
        }

        let (base_dir, rel_path) = if let Some(rest) = url_path.strip_prefix("/dist/") {
            (dist_dir, rest)
        } else if url_path == "/" {
            (viewer_dir, "index.html")
        } else {
            (viewer_dir, url_path.trim_start_matches('/'))
        };

        if rel_path.contains("..") {
            let _ = request.respond(Response::from_string("forbidden").with_status_code(403));
            continue;
        }

        let file_path = base_dir.join(rel_path);
        match fs::read(&file_path) {
            Ok(bytes) => {
                let ctype = content_type_for(&file_path);
                let mut resp = Response::from_data(bytes);
                resp.add_header(Header::from_bytes("Content-Type", ctype).unwrap());
                let _ = request.respond(resp);
            }
            Err(_) => {
                let _ = request.respond(Response::from_string("not found").with_status_code(404));
            }
        }
    }
    Ok(())
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("glb") => "model/gltf-binary",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}
