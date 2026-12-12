//! Install the GitUI button and HC address menu in a copy of a Herdr layout.

#[path = "herdr-sidebar.rs"]
mod sidebar;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::{Command, ExitCode};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "Usage: herdr-gitui --install\n       herdr-gitui [layout (default: main)] [--gitui <launcher executable>]\n       herdr-gitui --update";
const MANAGED: &str = ".gitui-managed";
// The first installer (16518b7) did not write a manifest.
const LEGACY_MANIFEST: &str = concat!(
    "mod.json e8e0a91d23a0addf19f9f4dab48f597f252a1d44e5063e4d6ae884a88cbf735d\n",
    "main.js e838500419e87f103355c5c022dd340e304ce18623e38916bd62d3fa9551f969\n",
    "repository.js e8e61a0891983c12fcee6b81792d6d294e571e75c56678ca3d1ba0d349b9451d\n",
);
type Files = BTreeMap<String, Vec<u8>>;

fn gitui_files() -> Files {
    Files::from([
        ("mod.json".into(), include_bytes!("../herdr/mod.json").to_vec()),
        ("main.js".into(), include_bytes!("../herdr/main.js").to_vec()),
        ("repository.js".into(), include_bytes!("../herdr/repository.js").to_vec()),
    ])
}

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

fn manifest(files: &Files) -> String {
    files.iter().map(|(name, bytes)| format!("{name} {}\n", fingerprint(bytes))).collect()
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().expect("mod file has a parent"))?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

fn update_mod(dir: &Path, files: &Files) -> Result<bool> {
    if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Ok(false);
    }
    let marker = dir.join(MANAGED);
    let recorded = match fs::read_to_string(&marker) {
        Ok(manifest) => manifest,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !dir.ends_with("gitui") {
                return Ok(false);
            }
            LEGACY_MANIFEST.into()
        }
        Err(error) => return Err(error.into()),
    };
    let hashes: HashMap<_, _> = recorded.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut changes = Vec::new();
    for (name, bytes) in files {
        let path = dir.join(name);
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return Ok(false);
        }
        let current = fs::read(&path)?;
        if &current == bytes {
            continue;
        }
        if hashes.get(name.as_str()).copied() != Some(fingerprint(&current).as_str()) {
            eprintln!("herdr-gitui: skipping modified or unmanaged file {}", path.display());
            return Ok(false);
        }
        changes.push((path, bytes));
    }
    for (path, bytes) in changes {
        replace(&path, bytes)?;
    }
    let bundled = manifest(files);
    if recorded != bundled {
        replace(&marker, bundled.as_bytes())?;
    }
    Ok(true)
}

fn plugin_layout(layouts: &Path, name: &str, gitui: Option<&Path>) -> Result<Value> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', ':']) {
        return Err("pass a layout name, not a path".into());
    }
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
        return Err(format!(
            "Layout {name:?} has no Changes panel. Select a layout with Changes in Herdr and retry."
        )
        .into());
    }
    Ok(layout)
}

fn install(home: &Path, name: &str, gitui: Option<&Path>) -> Result<String> {
    let layouts = home.join("layouts");
    let previous = plugin_layout(&layouts, name, gitui)?;
    let mut layout = previous.clone();
    let mut lists = BTreeSet::new();
    sidebar::connect(&mut layout, &mut lists);
    let target_name = format!("{name}-gitui");
    let target = layouts.join(format!("{target_name}.json"));
    let existing = existing_layout(&target, &layout, &previous)?;

    let mods = home.join("mods");
    let mut packages = vec![(mods.join("gitui"), gitui_files())];
    for list in lists {
        packages.push((mods.join(format!("gitui-{list}")), sidebar::files(&mods, list)?));
    }
    fs::create_dir_all(&mods)?;
    let mut created = Vec::new();
    let result = install_mods(packages, &mut created).and_then(|()| {
        if existing.as_ref() == Some(&layout) {
            return Ok(());
        }
        let mut data = serde_json::to_vec_pretty(&layout)?;
        data.push(b'\n');
        if existing.is_some() { replace(&target, &data) } else { write_new(&target, &data) }
    });
    if let Err(err) = result {
        for dir in created {
            let _ = fs::remove_dir_all(dir);
        }
        return Err(err);
    }
    Ok(target_name)
}

// Only migrate an exact copy of the old button-only layout, never a user's edits.
fn existing_layout(target: &Path, layout: &Value, previous: &Value) -> Result<Option<Value>> {
    if !target.try_exists()? {
        return Ok(None);
    }
    if !target.is_symlink()
        && target.is_file()
        && let Ok(old) = serde_json::from_slice::<Value>(&fs::read(target)?)
        && (&old == layout || &old == previous)
    {
        return Ok(Some(old));
    }
    Err(format!("{} already exists; refusing to overwrite", target.display()).into())
}

fn install_mods(packages: Vec<(PathBuf, Files)>, created: &mut Vec<PathBuf>) -> Result<()> {
    for (dir, files) in packages {
        if dir.try_exists()? {
            if !update_mod(&dir, &files)? {
                return Err(format!(
                    "Modified or incomplete plugin at {}; left unchanged",
                    dir.display()
                )
                .into());
            }
            continue;
        }
        fs::create_dir(&dir)?;
        created.push(dir.clone());
        for (name, bytes) in &files {
            write_new(&dir.join(name), bytes)?;
        }
        write_new(&dir.join(MANAGED), manifest(&files).as_bytes())?;
    }
    Ok(())
}

fn update(mods: &Path) -> Result<()> {
    if update_mod(&mods.join("gitui"), &gitui_files())? {
        for list in sidebar::LISTS {
            let dir = mods.join(format!("gitui-{list}"));
            if dir.join(MANAGED).is_file() {
                update_mod(&dir, &sidebar::files(mods, list)?)?;
            }
        }
    }
    Ok(())
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

fn herdr_cli() -> Option<PathBuf> {
    if let Some(cli) = on_path("herdr-app") {
        return Some(cli);
    }
    let app = PathBuf::from("/Applications/Herdr.app/Contents/MacOS/Herdr");
    (cfg!(target_os = "macos") && app.is_file()).then_some(app)
}

fn active_layout(cli: &Path) -> Option<String> {
    let output = Command::new(cli).arg("status").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let status: Value = serde_json::from_slice(&output.stdout).ok()?;
    status["layout"].as_str().map(str::to_owned)
}

fn auto_install(home: &Path, gitui: Option<PathBuf>) -> Result<()> {
    let layouts = home.join("layouts");
    if !layouts.is_dir() {
        return Err("Open Herdr App once to create its layouts, then try again.".into());
    }
    let gitui = gitui
        .or_else(|| on_path("gitui-launcher"))
        .ok_or("Missing gitui-launcher. Install the full GitUI package and try again.")?;
    let cli = herdr_cli();
    let active = cli.as_deref().and_then(active_layout);
    let name = match active.as_deref() {
        Some(name) => name.strip_suffix("-gitui").unwrap_or(name),
        None if layouts.join("main-graph.json").is_file() => "main-graph",
        None => "main",
    };
    let target = install(home, name, Some(&gitui))?;
    let switched = active.as_ref() == Some(&target)
        || cli.is_some_and(|cli| {
            Command::new(cli)
                .args(["do", "layout.switch", "--name", &target])
                .output()
                .is_ok_and(|output| output.status.success())
        });
    if switched {
        println!("Installed and enabled in {target}.");
    } else {
        println!("Installed. Select the {target} layout in Herdr to enable the plugin.");
    }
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
        return update(&app_home()?.join("mods"));
    }
    let auto = args.next_if(|arg| arg == "--install").is_some();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some("--gitui") if gitui.is_none() => {
                gitui = Some(PathBuf::from(args.next().ok_or("--gitui requires a path")?));
            }
            Some(name) if !auto && !name.starts_with('-') && layout.is_none() => {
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
    let home = app_home()?;
    if auto {
        return auto_install(&home, gitui);
    }
    let target = install(&home, layout.as_deref().unwrap_or("main"), gitui.as_deref())?;
    println!("Installed. Activate with: herdr-app do layout.switch --name {target:?}");
    Ok(())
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
