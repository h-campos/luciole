//! Ajoute l'icône et la fiche d'identité du programme, préparées par `outils/ressources.py`.
fn main() {
    println!("cargo:rerun-if-changed=assets/luciole.res");
    println!("cargo:rustc-link-arg-bins={}/assets/luciole.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
}
