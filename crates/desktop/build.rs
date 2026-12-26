//! Gives the Windows program its icon, its name and its version. Does nothing for other systems.

use std::{env, error::Error, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let icon = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("../../packaging/icon/agentmind.ico");
    println!("cargo::rerun-if-changed={}", icon.display());
    let version = env::var("CARGO_PKG_VERSION")?;
    let numbers = version.replace('.', ",");
    // Windows shows FileDescription as the name of the program, in the Task Manager and on the taskbar.
    let resources = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
{{
    BLOCK "StringFileInfo"
    {{
        BLOCK "040904b0"
        {{
            VALUE "FileDescription", "AgentMind"
            VALUE "ProductName", "AgentMind"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
            VALUE "OriginalFilename", "agentmind-desktop.exe"
            VALUE "LegalCopyright", "AgentMind contributors, MIT License"
        }}
    }}
    BLOCK "VarFileInfo"
    {{
        VALUE "Translation", 0x409, 1200
    }}
}}
"#,
        icon = icon.display().to_string().replace('\\', "\\\\"),
    );
    let file = Path::new(&env::var("OUT_DIR")?).join("agentmind.rc");
    fs::write(&file, resources)?;
    embed_resource::compile(&file, embed_resource::NONE).manifest_required()?;
    Ok(())
}
