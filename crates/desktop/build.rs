//! Gives the Windows program its icon. Does nothing for other systems.

fn main() {
    println!("cargo::rerun-if-changed=icon.rc");
    println!("cargo::rerun-if-changed=../../packaging/icon/agentmind.ico");
    embed_resource::compile("icon.rc", embed_resource::NONE).manifest_required().unwrap();
}
