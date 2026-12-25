//! La partie en cours : le moteur tourne dans un fil de travail, ses sorties s'ajoutent à une liste d'événements
//! que la page lit, et ses questions attendent la réponse du joueur.
//!
//! Le moteur parle par sa console (`aria_moteur::console::Console`) : `entree`, `sortie` et `choisir` (le choix
//! devient des boutons sur la page). Une seule partie à la fois : elle tient le serveur du MJ (la carte graphique)
//! du début à la fin.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use aria_moteur::choix::OptionChoix;
use aria_moteur::console::{Console, Interrompu};
use serde::Serialize;
use serde_json::{Value, json};

/// On garde les derniers événements : la page reprend le fil après un rechargement.
pub const EVENEMENTS_MAX: usize = 4000;

/// Ce qu'on note au journal de l'appli : (genre, bilan).
pub type Noter = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Un événement de la partie, numéroté : un texte du moteur, une question, un menu, la réponse du joueur, la fin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evenement {
    pub n: u64,
    #[serde(rename = "type")]
    pub type_: String,
    pub texte: String,
}

/// Ce que la page sait de la partie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EtatPartie {
    pub actif: bool,
    /// « campagne », « personnage » ou « banc ».
    pub nature: String,
    pub titre: String,
    pub campagne: Option<String>,
    /// La question posée au joueur, tant qu'elle attend sa réponse.
    pub attend: Option<String>,
    pub arret: bool,
    pub erreur: Option<String>,
    pub dernier: u64,
}

/// Les événements d'après un numéro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lot {
    pub evenements: Vec<Evenement>,
    pub actif: bool,
    pub attend: Option<String>,
    pub dernier: u64,
}

/// Comment se termine le travail d'une partie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fin {
    Terminee,
    /// Le joueur l'a arrêtée.
    Interrompue,
    /// Une erreur l'a arrêtée : son texte est donné à la page.
    Erreur(String),
}

impl From<Interrompu> for Fin {
    fn from(_: Interrompu) -> Self {
        Fin::Interrompue
    }
}

#[derive(Default)]
struct Interne {
    evenements: Vec<Evenement>,
    numero: u64,
    reponse: Option<String>,
    actif: bool,
    nature: String,
    titre: String,
    campagne: Option<String>,
    attend: Option<String>,
    arret: bool,
    erreur: Option<String>,
    carte: Option<Value>,
    combat: Option<Value>,
}

impl Interne {
    fn ajouter(&mut self, type_: &str, texte: &str) {
        self.numero += 1;
        self.evenements.push(Evenement {
            n: self.numero,
            type_: type_.to_owned(),
            texte: texte.to_owned(),
        });
        if self.evenements.len() > EVENEMENTS_MAX {
            let trop = self.evenements.len() - EVENEMENTS_MAX;
            self.evenements.drain(..trop);
        }
    }

    fn apres(&self, apres: u64) -> Vec<Evenement> {
        self.evenements.iter().filter(|e| e.n > apres).cloned().collect()
    }
}

/// Une partie déjà en cours.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Une partie est déjà en cours : termine-la d'abord.")]
pub struct PartieEnCours;

/// La partie en cours, partagée entre les commandes de l'interface et le fil de travail.
pub struct Partie {
    etat: Mutex<Interne>,
    signal: Condvar,
    noter: Noter,
}

impl Partie {
    pub fn new(noter: Noter) -> Arc<Self> {
        Arc::new(Self {
            etat: Mutex::new(Interne::default()),
            signal: Condvar::new(),
            noter,
        })
    }

    fn verrou(&self) -> MutexGuard<'_, Interne> {
        self.etat.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Démarre une partie dans un fil de travail. `travail` reçoit la console de la partie.
    pub fn demarrer<F>(
        self: &Arc<Self>,
        nature: &str,
        titre: &str,
        campagne: Option<String>,
        travail: F,
    ) -> Result<(), PartieEnCours>
    where
        F: FnOnce(&mut dyn Console) -> Fin + Send + 'static,
    {
        {
            let mut e = self.verrou();
            if e.actif {
                return Err(PartieEnCours);
            }
            *e = Interne {
                actif: true,
                nature: nature.to_owned(),
                titre: titre.to_owned(),
                campagne,
                ..Interne::default()
            };
        }
        (self.noter)("partie", &format!("Partie démarrée : {titre}."));
        let partie = Arc::clone(self);
        std::thread::Builder::new()
            .name("partie".to_owned())
            .spawn(move || partie.courir(travail))
            .map(|_| ())
            .map_err(|_| PartieEnCours)?;
        Ok(())
    }

    fn courir<F>(self: Arc<Self>, travail: F)
    where
        F: FnOnce(&mut dyn Console) -> Fin,
    {
        let mut console = ConsolePartie {
            partie: Arc::clone(&self),
        };
        let fin = travail(&mut console);
        let banc = self.verrou().nature == "banc";
        match fin {
            Fin::Terminee => {}
            Fin::Interrompue => {
                let texte = if banc {
                    "\nInterrompu."
                } else {
                    "\nPartie interrompue."
                };
                self.verrou().ajouter("texte", texte);
            }
            Fin::Erreur(erreur) => {
                {
                    let mut e = self.verrou();
                    e.erreur = Some(erreur.clone());
                    e.ajouter(
                        "texte",
                        &format!("\nLa partie s'est arrêtée sur une erreur ({erreur})."),
                    );
                }
                (self.noter)("partie", &format!("Erreur : {erreur}"));
            }
        }
        let titre = {
            let mut e = self.verrou();
            e.actif = false;
            e.attend = None;
            e.ajouter("fin", "");
            e.titre.clone()
        };
        self.signal.notify_all();
        (self.noter)("partie", &format!("Partie terminée : {titre}."));
    }

    /// La réponse du joueur à la question en cours.
    pub fn repondre(&self, texte: &str) -> Result<(), String> {
        let mut e = self.verrou();
        if e.attend.is_none() || e.reponse.is_some() {
            return Err("Le jeu n'attend pas de réponse en ce moment.".to_owned());
        }
        e.reponse = Some(texte.to_owned());
        // La question est répondue : la page voit tout de suite que le jeu a repris la main.
        e.attend = None;
        drop(e);
        self.signal.notify_all();
        Ok(())
    }

    /// Demande l'arrêt : la prochaine question du moteur rend `Interrompu`.
    pub fn arreter(&self) {
        self.verrou().arret = true;
        self.signal.notify_all();
    }

    pub fn etat(&self) -> EtatPartie {
        let e = self.verrou();
        EtatPartie {
            actif: e.actif,
            nature: e.nature.clone(),
            titre: e.titre.clone(),
            campagne: e.campagne.clone(),
            attend: e.attend.clone(),
            arret: e.arret,
            erreur: e.erreur.clone(),
            dernier: e.numero,
        }
    }

    /// Vrai si une partie tourne (une seule à la fois ; on ne met pas à jour l'appli pendant une partie ou un banc).
    pub fn active(&self) -> bool {
        self.verrou().actif
    }

    /// Pourquoi une mise à jour doit attendre : une partie ou un banc tourne. `None` sinon.
    pub fn raison_d_attendre(&self) -> Option<String> {
        self.active()
            .then(|| "une partie ou un banc est en cours : termine-le d'abord".to_string())
    }

    /// La campagne ouverte, qu'on ne jette pas pendant qu'on y joue.
    pub fn campagne_ouverte(&self) -> Option<String> {
        let e = self.verrou();
        if e.actif { e.campagne.clone() } else { None }
    }

    /// La carte de la campagne en cours, telle que le moteur l'a posée.
    pub fn carte(&self) -> Option<Value> {
        self.verrou().carte.clone()
    }

    /// La carte du combat à pied en cours.
    pub fn combat(&self) -> Option<Value> {
        self.verrou().combat.clone()
    }

    /// Les événements numérotés après `apres` ; attend jusqu'à `attente` s'il n'y en a pas encore.
    pub fn evenements(&self, apres: u64, attente: Duration) -> Lot {
        let mut e = self.verrou();
        if !attente.is_zero() && e.actif && e.apres(apres).is_empty() {
            e = self
                .signal
                .wait_timeout(e, attente)
                .map(|(garde, _)| garde)
                .unwrap_or_else(|poison| poison.into_inner().0);
        }
        Lot {
            evenements: e.apres(apres),
            actif: e.actif,
            attend: e.attend.clone(),
            dernier: e.numero,
        }
    }

    /// Le jeu se ferme : arrête la partie et lui laisse `delai` pour se sauvegarder et arrêter le serveur du MJ. Quand
    /// elle attend le joueur, c'est immédiat ; quand le MJ réfléchit, elle n'a pas le temps de finir, et la dernière
    /// sauvegarde vaut. Vrai si elle est terminée.
    pub fn fermer(&self, delai: Duration) -> bool {
        if !self.active() {
            return true;
        }
        self.arreter();
        self.attendre_la_fin(delai)
    }

    /// Attend que la partie se termine, `delai` au plus ; vrai si elle est terminée.
    pub fn attendre_la_fin(&self, delai: Duration) -> bool {
        let e = self.verrou();
        let (e, _) = self
            .signal
            .wait_timeout_while(e, delai, |e| e.actif)
            .unwrap_or_else(PoisonError::into_inner);
        !e.actif
    }

    fn attendre(&self, type_: &str, texte: &str, attend: &str) -> Result<String, Interrompu> {
        let mut e = self.verrou();
        e.reponse = None;
        e.attend = Some(attend.to_owned());
        e.ajouter(type_, texte);
        self.signal.notify_all();
        while e.reponse.is_none() && !e.arret {
            e = self.signal.wait(e).unwrap_or_else(PoisonError::into_inner);
        }
        e.attend = None;
        if e.arret {
            return Err(Interrompu);
        }
        Ok(e.reponse.take().unwrap_or_default())
    }

    fn dire(&self, type_: &str, texte: &str) {
        self.verrou().ajouter(type_, texte);
        self.signal.notify_all();
    }
}

/// La console que la partie donne au moteur.
struct ConsolePartie {
    partie: Arc<Partie>,
}

impl Console for ConsolePartie {
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
        let reponse = self.partie.attendre("invite", invite, invite)?;
        self.partie.dire("joueur", &reponse);
        Ok(reponse)
    }

    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
        // Un banc ne pose aucune question : c'est sa sortie, une ligne par situation, qui lui apprend qu'on
        // l'interrompt.
        let banc_arrete = {
            let e = self.partie.verrou();
            e.arret && e.nature == "banc"
        };
        if banc_arrete {
            return Err(Interrompu);
        }
        self.partie.dire("texte", texte);
        Ok(())
    }

    fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
        let menu = json!({
            "titre": titre,
            "options": options.iter().map(|o| json!({"libelle": o.libelle, "raison": o.raison})).collect::<Vec<_>>(),
        })
        .to_string();
        loop {
            let reponse = self.partie.attendre("menu", &menu, titre)?;
            let reponse = reponse.trim();
            let choisie = reponse
                .parse::<usize>()
                .ok()
                .filter(|n| reponse.bytes().all(|c| c.is_ascii_digit()) && *n >= 1)
                .and_then(|n| options.get(n - 1).map(|o| (n - 1, o)));
            if let Some((indice, option)) = choisie
                && option.active()
            {
                self.partie.dire("joueur", &option.libelle);
                return Ok(indice);
            }
        }
    }

    fn poser_la_carte(&mut self, vue: Option<Value>) {
        self.partie.verrou().carte = vue;
    }

    fn poser_le_combat(&mut self, vue: Option<Value>) {
        self.partie.verrou().combat = vue;
    }

    fn noter(&mut self, genre: &str, bilan: &str) {
        (self.partie.noter)(genre, bilan);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn partie() -> Arc<Partie> {
        Partie::new(Arc::new(|_, _| {}))
    }

    /// Attend qu'une question soit posée, puis y répond.
    fn repondre_quand(p: &Partie, texte: &str) {
        for _ in 0..500 {
            if p.etat().attend.is_some() {
                p.repondre(texte).unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("le moteur n'a rien demandé");
    }

    #[test]
    fn la_mise_a_jour_attend_la_fin_de_la_partie() {
        let p = partie();
        assert_eq!(p.raison_d_attendre(), None);
        p.demarrer("campagne", "Essai", None, |c| {
            let _ = c.entree("> ");
            Fin::Terminee
        })
        .unwrap();
        assert!(p.raison_d_attendre().unwrap().contains("en cours"));
        repondre_quand(&p, "Je pars");
        assert!(p.attendre_la_fin(Duration::from_secs(2)));
        assert_eq!(p.raison_d_attendre(), None);
    }

    #[test]
    fn fermer_le_jeu_arrete_la_partie_qui_attend_le_joueur() {
        let p = partie();
        assert!(p.fermer(Duration::ZERO), "rien ne tourne : rien à attendre");
        let sauvegardee = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let temoin = Arc::clone(&sauvegardee);
        p.demarrer("campagne", "Essai", None, move |c| {
            let fin = c.entree("> ").map_or_else(Fin::from, |_| Fin::Terminee);
            temoin.store(fin == Fin::Interrompue, std::sync::atomic::Ordering::SeqCst);
            fin
        })
        .unwrap();
        assert!(p.fermer(Duration::from_secs(2)));
        assert!(sauvegardee.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!p.active());
    }

    #[test]
    fn une_partie_ecrit_pose_une_question_et_finit() {
        let p = partie();
        p.demarrer("campagne", "Essai", Some("osaka".into()), |c| {
            if c.sortie("Bonjour").is_err() {
                return Fin::Interrompue;
            }
            match c.entree("> ") {
                Ok(r) if r == "salut" => Fin::Terminee,
                Ok(_) => Fin::Erreur("réponse inattendue".into()),
                Err(i) => i.into(),
            }
        })
        .unwrap();
        assert_eq!(p.campagne_ouverte(), Some("osaka".into()));
        repondre_quand(&p, "salut");
        assert!(p.attendre_la_fin(Duration::from_secs(5)));
        let types: Vec<String> = p
            .evenements(0, Duration::ZERO)
            .evenements
            .into_iter()
            .map(|e| e.type_)
            .collect();
        assert_eq!(types, ["texte", "invite", "joueur", "fin"]);
        assert!(p.repondre("trop tard").is_err());
    }

    #[test]
    fn une_seule_partie_a_la_fois_et_l_arret_interrompt() {
        let p = partie();
        p.demarrer("campagne", "A", None, |c| match c.entree("> ") {
            Ok(_) => Fin::Terminee,
            Err(i) => i.into(),
        })
        .unwrap();
        assert_eq!(
            p.demarrer("campagne", "B", None, |_| Fin::Terminee),
            Err(PartieEnCours)
        );
        for _ in 0..500 {
            if p.etat().attend.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        p.arreter();
        assert!(p.attendre_la_fin(Duration::from_secs(5)));
        let textes: Vec<String> = p
            .evenements(0, Duration::ZERO)
            .evenements
            .into_iter()
            .map(|e| e.texte)
            .collect();
        assert!(textes.contains(&"\nPartie interrompue.".to_owned()));
    }

    #[test]
    fn un_menu_refuse_une_option_grisee_et_rend_l_indice() {
        let p = partie();
        p.demarrer("campagne", "Menu", None, |c| {
            let options = [
                OptionChoix::possible("Attaquer"),
                OptionChoix::grisee("Recharger", "plein"),
            ];
            match c.choisir("Ton tour", &options) {
                Ok(0) => Fin::Terminee,
                Ok(_) => Fin::Erreur("mauvais choix".into()),
                Err(i) => i.into(),
            }
        })
        .unwrap();
        repondre_quand(&p, "2");
        repondre_quand(&p, "1");
        assert!(p.attendre_la_fin(Duration::from_secs(5)));
        let lot = p.evenements(0, Duration::ZERO);
        let menu: Value = serde_json::from_str(&lot.evenements[0].texte).unwrap();
        assert_eq!(menu["options"][1]["raison"], "plein");
        assert!(
            lot.evenements
                .iter()
                .any(|e| e.type_ == "joueur" && e.texte == "Attaquer")
        );
        assert!(p.etat().erreur.is_none());
    }

    #[test]
    fn une_erreur_est_dite_a_la_page() {
        let p = partie();
        p.demarrer("banc", "Banc", None, |_| Fin::Erreur("serveur absent".into()))
            .unwrap();
        assert!(p.attendre_la_fin(Duration::from_secs(5)));
        assert_eq!(p.etat().erreur.as_deref(), Some("serveur absent"));
    }
}
