//! Installs the Herdr plugin and creates a layout with an Open in GitUI button.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::ExitCode;
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "Usage: herdr-gitui [layout (default: main)] [--gitui <launcher executable>]\n       herdr-gitui --update";
const MANAGED: &str = ".gitui-managed";
// The first installer (16518b7) did not write a manifest.
const LEGACY_MANIFEST: &str = concat!(
    "mod.json e8e0a91d23a0addf19f9f4dab48f597f252a1d44e5063e4d6ae884a88cbf735d\n",
    "main.js e838500419e87f103355c5c022dd340e304ce18623e38916bd62d3fa9551f969\n",
    "repository.js e8e61a0891983c12fcee6b81792d6d294e571e75c56678ca3d1ba0d349b9451d\n",
);
const MOD_FILES: &[(&str, &[u8])] = &[
    ("mod.json", include_bytes!("../herdr/mod.json")),
    ("main.js", include_bytes!("../herdr/main.js")),
    ("repository.js", include_bytes!("../herdr/repository.js")),
];

fn app_home() -> Result<PathBuf> {
    // herdr-app/src/mods.rs uses XDG or the profile's .config even on Windows.
    let get = |key| env::var_os(key).filter(|s| !s.is_empty()).map(PathBuf::from);
    if let Some(home) = get("HERDR_APP_HOME") {
        return Ok(home);
    }
    if let Some(config) = get("XDG_CONFIG_HOME") {
        return Ok(config.join("herdr-app"));
    }
    Ok(env::home_dir()
        .ok_or("could not find the user home; set HERDR_APP_HOME")?
        .join(".config/herdr-app"))
}

fn launcher(path: &Path) -> Result<String> {
    let path = path::absolute(path)?;
    let metadata = path.metadata().map_err(|err| format!("{}: {err}", path.display()))?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = true;
    if !metadata.is_file() || !executable {
        return Err(format!("not an executable launcher: {}", path.display()).into());
    }
    Ok(path.to_str().ok_or("launcher path is not valid UTF-8")?.into())
}

fn add_button(node: &mut Value, button: &Value, found: &mut bool) -> Result<()> {
    let node = node.as_object_mut().ok_or("layout node must be an object")?;
    if matches!(node.get("id").and_then(Value::as_str), Some("gitui-button" | "gitui-changes")) {
        return Err("layout already contains GitUI blocks".into());
    }
    let kind = node.get("content").and_then(|content| content["mod"].as_str());
    let is_changes = matches!(kind, Some("changes" | "zed-changes"));
    if let Some(children) = node.get_mut("children") {
        let children = children.as_array_mut().ok_or("layout children must be an array")?;
        if is_changes && !children.is_empty() {
            return Err("Changes panel unexpectedly has children".into());
        }
        for child in children {
            add_button(child, button, found)?;
        }
    }
    if is_changes {
        if *found {
            return Err("expected exactly one Changes panel".into());
        }
        *found = true;
        let content = node.shift_remove("content").unwrap();
        // Keep the outer id so the existing Changes toggle still selects this panel.
        node.insert("type".into(), json!("column"));
        node.insert("resizable".into(), json!(false));
        node.insert(
            "children".into(),
            json!([
                {"id": "gitui-button", "type": "block", "size": {"px": 32}, "content": button},
                {"id": "gitui-changes", "type": "block", "content": content},
            ]),
        );
    }
    Ok(())
}

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let write = || -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        if let Err(err) = file.write_all(data) {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(err);
        }
        Ok(())
    };
    write().map_err(|err| format!("{}: {err}", path.display()).into())
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn bundled_manifest() -> String {
    MOD_FILES.iter().map(|&(name, bytes)| format!("{name} {}\n", fingerprint(bytes))).collect()
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().expect("mod file has a parent"))?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

fn update_mod(home: &Path) -> Result<()> {
    let dir = home.join("mods/gitui");
    if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(());
    }
    let marker = dir.join(MANAGED);
    let recorded = match fs::read_to_string(&marker) {
        Ok(manifest) => manifest,
        Err(error) if error.kind() == io::ErrorKind::NotFound => LEGACY_MANIFEST.into(),
        Err(error) => return Err(error.into()),
    };
    let hashes: HashMap<_, _> = recorded.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut changes = Vec::new();
    for &(name, bytes) in MOD_FILES {
        let path = dir.join(name);
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Ok(());
        }
        let current = fs::read(&path)?;
        if current == bytes {
            continue;
        }
        if hashes.get(name).copied() != Some(fingerprint(&current).as_str()) {
            eprintln!("herdr-gitui: skipping modified or unmanaged file {}", path.display());
            return Ok(());
        }
        changes.push((path, bytes));
    }
    for (path, bytes) in changes {
        replace(&path, bytes)?;
    }
    let bundled = bundled_manifest();
    if recorded != bundled {
        replace(&marker, bundled.as_bytes())?;
    }
    Ok(())
}

fn install(home: &Path, name: &str, gitui: Option<&Path>) -> Result<()> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', ':']) {
        return Err("pass a layout name, not a path".into());
    }
    let layouts = home.join("layouts");
    let source = layouts.join(format!("{name}.json"));
    let data = fs::read(&source).map_err(|err| format!("{}: {err}", source.display()))?;
    let mut layout =
        serde_json::from_slice(&data).map_err(|err| format!("{}: {err}", source.display()))?;
    let mut button = json!({"mod": "gitui"});
    if let Some(path) = gitui {
        button["props"] = json!({"gitui": launcher(path)?});
    }
    let mut found = false;
    add_button(&mut layout, &button, &mut found)?;
    if !found {
        return Err("expected exactly one Changes panel".into());
    }
    let mut data = serde_json::to_vec_pretty(&layout)?;
    data.push(b'\n');

    let target_name = format!("{name}-gitui");
    let target = layouts.join(format!("{target_name}.json"));
    match target.symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("{}: {err}", target.display()).into()),
        Ok(_) => {
            return Err(
                format!("{} already exists; refusing to overwrite", target.display()).into()
            );
        }
    }
    let mods = home.join("mods");
    fs::create_dir_all(&mods)?;
    let mod_dir = mods.join("gitui");
    fs::create_dir(&mod_dir).map_err(|err| format!("{}: {err}", mod_dir.display()))?;
    let write = || -> Result<()> {
        for (name, bytes) in MOD_FILES {
            write_new(&mod_dir.join(name), bytes)?;
        }
        write_new(&mod_dir.join(MANAGED), bundled_manifest().as_bytes())?;
        write_new(&target, &data)
    };
    if let Err(err) = write() {
        let _ = fs::remove_dir_all(&mod_dir);
        return Err(err);
    }
    println!("Installed. Activate with: herdr-app do layout.switch --name {target_name:?}");
    Ok(())
}

fn run() -> Result<()> {
    let mut layout = None;
    let mut gitui = None;
    let mut args = env::args_os().skip(1).peekable();
    if args.next_if(|arg| arg == "--update").is_some() {
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        return update_mod(&app_home()?);
    }
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some("--gitui") if gitui.is_none() => {
                gitui = Some(PathBuf::from(args.next().ok_or("--gitui requires a path")?));
            }
            Some(name) if !name.starts_with('-') && layout.is_none() => {
                layout = Some(name.to_owned())
            }
            _ => return Err(USAGE.into()),
        }
    }
    let gitui = gitui.or_else(|| {
        let launcher = env::current_exe()
            .ok()?
            .with_file_name(format!("gitui-launcher{}", env::consts::EXE_SUFFIX));
        launcher.is_file().then_some(launcher)
    });
    install(&app_home()?, layout.as_deref().unwrap_or("main"), gitui.as_deref())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("herdr-gitui: {err}");
            ExitCode::FAILURE
        }
    }
}
