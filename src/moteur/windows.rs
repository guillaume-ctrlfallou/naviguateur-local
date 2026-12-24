use cef::*;

/// Appelé par `bootstrap.exe`, qui fournit la sandbox.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn RunWinMain(
    instance: sys::HINSTANCE,
    _ligne: *const u8,
    _affichage: i32,
    sandbox_info: *mut u8,
) -> i32 {
    super::lancer(&MainArgs { instance }, sandbox_info)
}
