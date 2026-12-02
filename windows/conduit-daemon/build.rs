fn main() {
    let proto = "../../proto/conduit.proto";
    println!("cargo:rerun-if-changed={proto}");
    prost_build::compile_protos(&[proto], &["../../proto"]).expect("protoc failed");
    println!("cargo:rerun-if-changed=conduit-control.manifest");
    println!("cargo:rerun-if-changed=assets/conduit-icon-dark.ico");
    #[cfg(windows)]
    {
        winres::WindowsResource::new()
            .set_icon("assets/conduit-icon-dark.ico")
            .set_manifest_file("conduit-control.manifest")
            .set("ProductName", "Conduit")
            .set("FileDescription", "Conduit")
            .set("InternalName", "Conduit")
            .compile()
            .expect("Could not embed Conduit icon, DPI manifest, and metadata");
    }
}
