use clap::Parser;
use std::path::PathBuf;

/// Extract extensive metadata from any file.
#[derive(Parser)]
#[command(name = "metabeam", version)]
struct Args {
    /// Files to inspect
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Compact JSON (default is pretty)
    #[arg(long)]
    compact: bool,
}

fn main() {
    let args = Args::parse();
    let multi = args.files.len() > 1;
    let mut failed = false;
    for path in &args.files {
        match metabeam_core::parse_path(path) {
            Ok(report) => {
                if multi {
                    println!("==> {}", path.display());
                }
                let json = if args.compact {
                    serde_json::to_string(&report)
                } else {
                    serde_json::to_string_pretty(&report)
                }
                .expect("serialize");
                println!("{json}");
            }
            Err(e) => {
                eprintln!("error: {}: {e}", path.display());
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
