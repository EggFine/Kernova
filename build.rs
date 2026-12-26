fn main() {
    println!("cargo:rerun-if-changed=assets/kernova.rc");
    println!("cargo:rerun-if-changed=assets/kernova.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/kernova.rc", embed_resource::NONE)
            .manifest_required()
            .expect("could not embed the Kernova application icon");
    }
}
