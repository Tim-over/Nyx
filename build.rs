//! Script de compilation : intègre l'icône, le manifeste et les informations de version
//! dans l'exécutable Windows. Un .exe avec une identité complète (éditeur, version,
//! copyright, manifeste) est mieux reconnu par Windows et les antivirus.

fn main() {
    println!("cargo:rerun-if-changed=assets/nyx.ico");
    println!("cargo:rerun-if-changed=assets/nyx.manifest");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/nyx.ico")
            .set_manifest_file("assets/nyx.manifest")
            .set("ProductName", "Nyx")
            .set("FileDescription", "Nyx - navigateur web leger")
            .set("CompanyName", "tim_over")
            .set("LegalCopyright", "Copyright 2026 tim_over - Apache License 2.0")
            .set("OriginalFilename", "Nyx.exe")
            .set("InternalName", "Nyx")
            .set("Comments", "https://github.com/Tim-over/Nyx");
        // Un échec ici ne doit pas empêcher la compilation : l'exe aura juste l'icône par défaut.
        if let Err(err) = res.compile() {
            println!("cargo:warning=Ressources Windows non intégrées : {err}");
        }
    }
}
