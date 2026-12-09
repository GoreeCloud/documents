// SPDX-License-Identifier: AGPL-3.0-or-later
use goreecloud_documents::{LIMIT, Store};
use std::{fs::File, io::Read, path::Path};
fn run() -> Result<(), String> {
    let root = std::env::var_os("DOCUMENTS_DATA").ok_or("DOCUMENTS_DATA required")?;
    let store = Store::open(root).map_err(|_| "private data directory required")?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = match args.as_slice() {
        [cmd] if cmd == "list" => serde_json::to_value(store.list().map_err(|_| "list failed")?),
        [cmd, id] if cmd == "verify" => {
            serde_json::to_value(store.verify(id).map_err(|_| "integrity check failed")?)
        }
        [cmd, path] if cmd == "import" => {
            let p = Path::new(path);
            let title = p
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("invalid filename")?;
            let f = File::open(p).map_err(|_| "open failed")?;
            if !f.metadata().map_err(|_| "metadata failed")?.is_file() {
                return Err("regular file required".into());
            }
            let mut data = Vec::new();
            f.take((LIMIT + 1) as u64)
                .read_to_end(&mut data)
                .map_err(|_| "read failed")?;
            let (d, new) = store.import(title, &data).map_err(|_| "import rejected")?;
            Ok(serde_json::json!({"document":d,"created":new}))
        }
        _ => {
            return Err(
                "usage: documents list | import PATH | verify SHA256 (synthetic files only)".into(),
            );
        }
    };
    println!("{}", output.map_err(|_| "serialization failed")?);
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
