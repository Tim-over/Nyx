//! Script de compilation : intègre l'icône et les métadonnées dans l'exécutable Windows
//! (visible dans l'Explorateur, la barre des tâches et le menu Démarrer).

fn main() {
    println!("cargo:rerun-if-changed=assets/nyx.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/nyx.ico")
            .set("ProductName", "Nyx")
            .set("FileDescription", "Nyx — navigateur web léger")
            .set("CompanyName", "Tim-over");
        // Un échec ici ne doit pas empêcher la compilation : l'exe aura juste l'icône par défaut.
        if let Err(err) = res.compile() {
            println!("cargo:warning=Icône non intégrée à l'exécutable : {err}");
        }
    }
}
