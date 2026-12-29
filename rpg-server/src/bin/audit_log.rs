use std::path::Path;
use std::process;

use rpg_server::session_audit::audit_session_file;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("Usage: audit_log <session.jsonl> [more_sessions.jsonl...]");
        eprintln!("Audits one or more recorded JSONL playtest logs against universal simulation invariants.");
        process::exit(if args.is_empty() { 2 } else { 0 });
    }

    let mut any_failed = false;
    for path_str in &args {
        let path = Path::new(path_str);
        match audit_session_file(path) {
            Ok(report) => {
                println!("=== {} ===", path.display());
                println!("{}", report.format_summary());
                if !report.is_clean() {
                    any_failed = true;
                }
            }
            Err(err) => {
                eprintln!("Error auditing {}: {err}", path.display());
                any_failed = true;
            }
        }
    }

    if any_failed {
        process::exit(1);
    }
}
