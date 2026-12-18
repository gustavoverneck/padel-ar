//! No Windows, embute ícone, versão e manifesto no .exe: um programa identificado
//! é tratado com menos desconfiança pelo antivírus.
fn main() {
    println!("cargo:rerun-if-changed=assets/padel-ar.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/padel-ar.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
