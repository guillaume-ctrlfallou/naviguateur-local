//! Point d'entrée Linux. Sous Windows, `bootstrap.exe` charge la DLL (voir `moteur::windows`).

#[cfg(target_os = "windows")]
fn main() {
    eprintln!("Sous Windows, lancez naviguateur.exe depuis le paquet : la sandbox l'exige.");
    std::process::exit(1);
}

#[cfg(not(target_os = "windows"))]
fn main() {
    let args = cef::args::Args::new();
    std::process::exit(naviguateur::moteur::lancer(
        args.as_main_args(),
        std::ptr::null_mut(),
    ));
}
