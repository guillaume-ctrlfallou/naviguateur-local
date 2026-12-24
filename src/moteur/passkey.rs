//! Contournement d'un défaut de Windows Hello, vu aussi dans Chrome.
//!
//! Google propose la passkey sous le champ d'adresse et demande en même temps une clé dérivée
//! (extension PRF). Sur certains PC, Windows accepte le code PIN puis échoue (0x8009000B), alors que
//! la même passkey marche sans cette extension : https://issues.chromium.org/issues/572750567

use cef::*;

/// L'extension est facultative : beaucoup de clés ne la gèrent pas, et le site le voit dans la
/// réponse. Une demande faite par un bouton la garde, car des coffres chiffrés s'en servent.
/// `CredentialsContainer` n'est pas encore défini à ce moment, d'où le détour par son prototype.
const SCRIPT: &str = "(() => {
  if (!navigator.credentials) return;
  const acces = Object.getPrototypeOf(navigator.credentials), demander = acces.get;
  acces.get = { get(options) {
    if (options?.mediation !== 'conditional' || !options.publicKey?.extensions?.prf)
      return demander.apply(this, arguments);
    const { prf, ...extensions } = options.publicKey.extensions;
    return demander.call(this, { ...options, publicKey: { ...options.publicKey, extensions } });
  } }.get;
})()";

wrap_render_process_handler! {
    pub struct ProcessusPages;

    impl RenderProcessHandler {
        // Avant tout script de la page, dans chaque cadre.
        fn on_context_created(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            contexte: Option<&mut V8Context>,
        ) {
            if let Some(contexte) = contexte {
                contexte.eval(Some(&SCRIPT.into()), None, 0, Some(&mut None), Some(&mut None));
            }
        }
    }
}
