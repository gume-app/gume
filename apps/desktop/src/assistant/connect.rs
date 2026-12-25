//! Telling an assistant where the helper is, each in its own way. Nothing is
//! written into another program's settings: those ask the person themselves.

use std::path::{Path, PathBuf};

use serde_json::json;

/// The recipes, for assistants that take them.
const RECIPES: [(&str, &str); 2] = [
    (
        "talking-video-to-vertical",
        include_str!("../../../assistant/skills/talking-video-to-vertical/SKILL.md"),
    ),
    ("clean-up-speech", include_str!("../../../assistant/skills/clean-up-speech/SKILL.md")),
];

/// The helper program, beside this one, or why there is none to give.
pub(crate) fn helper() -> Result<PathBuf, &'static str> {
    let file = if cfg!(windows) { "gume-assistant.exe" } else { "gume-assistant" };
    let path = std::env::current_exe().map(|app| app.with_file_name(file)).unwrap_or_default();
    if is_passing(&path) {
        return Err("Move Gume to Applications first, and open it from there.");
    }
    if !path.is_file() {
        return Err("This copy of Gume came without the part that assistants need. Install it again.");
    }
    Ok(path)
}

/// A disk image, or where macOS runs what was only just downloaded.
fn is_passing(path: &Path) -> bool {
    cfg!(target_os = "macos") && (path.starts_with("/Volumes") || path.to_string_lossy().contains("/AppTranslocation/"))
}

/// What to call to start the helper. The Store's folder is closed to other
/// programs, which use the name it is given instead.
pub(crate) fn command(helper: &Path) -> String {
    let store = cfg!(windows) && helper.components().any(|part| part.as_os_str() == "WindowsApps");
    let whole = helper.to_string_lossy();
    if store { "gume-assistant.exe".into() } else { whole.into_owned() }
}

/// For the terminal.
pub(crate) fn claude_code(command: &str) -> String {
    let quoted = if cfg!(windows) { format!("\"{command}\"") } else { format!("'{}'", command.replace('\'', r"'\''")) };
    format!("claude mcp add --scope user gume -- {quoted}")
}

pub(crate) fn vs_code(command: &str) -> String {
    format!("vscode:mcp/install?{}", escaped(&json!({"name": "gume", "command": command}).to_string()))
}

pub(crate) fn lm_studio(command: &str) -> String {
    format!("lmstudio://add_mcp?name=gume&config={}", escaped(&base64(json!({"command": command}).to_string().as_bytes())))
}

fn escaped(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for part in bytes.chunks(3) {
        let at = |index: usize| u32::from(part.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for place in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * place) & 63) as usize];
            text.push(if place <= part.len() { letter.into() } else { '=' });
        }
    }
    text
}

fn downloads() -> Result<PathBuf, String> {
    let home = std::env::home_dir().ok_or("This computer has no home folder")?;
    let folder = home.join("Downloads");
    Ok(if folder.is_dir() { folder } else { home })
}

fn save(name: &str, files: &[File]) -> Result<PathBuf, String> {
    let path = crate::paths::unused(downloads()?.join(name));
    std::fs::write(&path, zip(files)).map_err(|error| format!("Couldn't save {name}: {error}"))?;
    Ok(path)
}

/// Saves the package that Claude Desktop installs, with the helper in it.
pub(crate) fn save_package(helper: &Path) -> Result<PathBuf, String> {
    let program = std::fs::read(helper).map_err(|error| format!("Couldn't read the helper: {error}"))?;
    let file = if cfg!(windows) { "server/gume-assistant.exe" } else { "server/gume-assistant" };
    let manifest = json!({
        "manifest_version": "0.3",
        "name": "gume",
        "display_name": "Gume",
        "version": crate::update::VERSION,
        "description": "Edit the video that is open in Gume: cut pauses, caption, reframe and export.",
        "author": {"name": "Gume"},
        "server": {
            "type": "binary",
            "entry_point": file,
            "mcp_config": {"command": format!("${{__dirname}}/{file}"), "args": [], "env": {}},
        },
        "compatibility": {"platforms": [if cfg!(windows) { "win32" } else { "darwin" }]},
    });
    let manifest = format!("{manifest:#}\n").into_bytes();
    save("Gume.mcpb", &[File::text("manifest.json", manifest), File { name: file.into(), bytes: program, runs: true }])
}

/// Saves the recipes, one ZIP each, and gives the last.
pub(crate) fn save_recipes() -> Result<PathBuf, String> {
    let mut last = PathBuf::new();
    for (name, text) in RECIPES {
        last = save(&format!("{name}.zip"), &[File::text(&format!("{name}/SKILL.md"), text.into())])?;
    }
    Ok(last)
}

struct File {
    name: String,
    bytes: Vec<u8>,
    runs: bool,
}

impl File {
    fn text(name: &str, bytes: Vec<u8>) -> Self {
        Self { name: name.into(), bytes, runs: false }
    }
}

/// A ZIP of small files, as they are.
fn zip(files: &[File]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for file in files {
        let start = out.len() as u32;
        let size = file.bytes.len() as u32;
        let mut about = Vec::new();
        // Version 2.0, names in UTF-8, not compressed, 1 January 2026.
        for part in [20u16, 1 << 11, 0, 0, (2026 - 1980) << 9 | 1 << 5 | 1] {
            about.extend(part.to_le_bytes());
        }
        for part in [crc32(&file.bytes), size, size, file.name.len() as u32] {
            about.extend(part.to_le_bytes());
        }
        out.extend(0x0403_4b50_u32.to_le_bytes());
        out.extend(&about);
        out.extend(file.name.as_bytes());
        out.extend(&file.bytes);

        list.extend(0x0201_4b50_u32.to_le_bytes());
        // Made on Unix, which is what gives the mode below its meaning.
        list.extend((3u16 << 8 | 20).to_le_bytes());
        list.extend(&about);
        // No comment, the first disk, no attributes of its own.
        list.extend([0; 6]);
        let mode: u32 = if file.runs { 0o100_755 } else { 0o100_644 };
        list.extend((mode << 16).to_le_bytes());
        list.extend(start.to_le_bytes());
        list.extend(file.name.as_bytes());
    }
    let (start, count) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(0x0605_4b50_u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0xEDB8_8320 } else { sum >> 1 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_survive_odd_folders() {
        if cfg!(not(windows)) {
            let line = claude_code("/Users/Zé d'Or/Gume.app/gume-assistant");
            assert_eq!(line, r"claude mcp add --scope user gume -- '/Users/Zé d'\''Or/Gume.app/gume-assistant'");
        }
        let link = vs_code("/a b/é");
        assert_eq!(link, "vscode:mcp/install?%7B%22name%22%3A%22gume%22%2C%22command%22%3A%22%2Fa%20b%2F%C3%A9%22%7D");
        assert!(lm_studio("/x").ends_with("config=eyJjb21tYW5kIjoiL3gifQ%3D%3D"));
        assert_eq!(["", "f", "fo", "foo"].map(|text| base64(text.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v"]);
    }

    #[test]
    fn a_disk_image_is_no_place_to_stay() {
        assert_eq!(is_passing(Path::new("/Volumes/Gume/Gume.app/Contents/MacOS/x")), cfg!(target_os = "macos"));
        assert!(!is_passing(Path::new("/Applications/Gume.app/Contents/MacOS/x")));
    }

    /// Checked by the system's own `unzip`.
    #[cfg(unix)]
    #[test]
    fn packages_unpack_with_what_was_put_in() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let folder = std::env::temp_dir().join(format!("gume-zip-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program: Vec<u8> = (0..100_000u32).map(|n| (n * 7) as u8).collect();
        let files = [File::text("a/é.md", "olá".into()), File { name: "run".into(), bytes: program.clone(), runs: true }];
        std::fs::write(folder.join("x.zip"), zip(&files)).unwrap();
        let done = std::process::Command::new("unzip").args(["-q", "x.zip"]).current_dir(&folder).status();
        match done {
            Ok(done) => {
                assert!(done.success());
                assert_eq!(std::fs::read(folder.join("run")).unwrap(), program);
                assert_eq!(std::fs::metadata(folder.join("run")).unwrap().permissions().mode() & 0o777, 0o755);
            }
            Err(_) => eprintln!("no unzip here"),
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn recipes_say_who_they_are_and_name_real_tools() {
        let tools: serde_json::Value = serde_json::from_str(include_str!("../../../assistant/src/tools.json")).unwrap();
        let tools: Vec<_> = tools.as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
        for (name, text) in RECIPES {
            assert!(text.starts_with(&format!("---\nname: {name}\ndescription: ")), "{name}");
            let called = text.split("call `").chain(text.split("Call `")).skip(1);
            for tool in called.filter_map(|rest| rest.split('`').next()).filter(|tool| tool.contains('_')) {
                assert!(tools.contains(&tool), "{name}: {tool}");
            }
        }
    }
}
