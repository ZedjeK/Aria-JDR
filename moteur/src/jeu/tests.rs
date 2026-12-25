//! `test_jeu.py`, `test_jeu_entree_sortie.py` et `test_fin.py` (la partie dans le jeu), avec les tests des autres
//! modules de la 0.3 qui attendaient le jeu ou le vrai prompt du MJ (amorce, carte, combat de partie, création,
//! familles, générateur, habillages, monde, personnages, trame, banc). Le faux MJ est le `ServeurScripte` du
//! moteur ; le joueur, une console qui rejoue ses réponses.
//!
//! Et les relevés de la 0.3 (`tests/donnees/jeu`, `releve_jeu.py`) : des parties complètes, rejouées avec les mêmes
//! scripts, doivent dire au joueur exactement la même chose, envoyer au LLM les mêmes requêtes, et écrire les mêmes
//! fichiers.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::campagne::essai::DossierTemporaire;
use crate::combat::{Fiche, Pion};
use crate::combat_joueur::tests::Script;
use crate::console::ConsoleScriptee;
use crate::grille::voisins;
use crate::llm::{ErreurLLM, Options, Replique, ServeurScripte};
use crate::outils::JOUEUR;
use crate::table::{REPRISE, json_python};

// --- La console du joueur ------------------------------------------------------------------------------------------

/// Le joueur d'une partie de test : ses réponses écrites à l'avance, ce qu'il a lu (`dits`, comme la liste `sortie`
/// des tests de la 0.3), le tout avec les questions (`journal`, « ? » devant), et les cartes posées.
#[derive(Default)]
struct Joueur {
    reponses: VecDeque<String>,
    dits: Vec<String>,
    journal: Vec<String>,
    cartes: Vec<Option<Value>>,
    menus: bool,
}

impl Joueur {
    fn new(reponses: &[&str]) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            reponses: reponses.iter().map(|r| r.to_string()).collect(),
            ..Self::default()
        }))
    }

    fn texte(&self) -> String {
        self.dits.join("\n")
    }
}

impl Console for Joueur {
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
        self.journal.push(format!("? {invite}"));
        self.reponses.pop_front().ok_or(Interrompu)
    }

    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
        self.dits.push(texte.to_string());
        self.journal.push(texte.to_string());
        Ok(())
    }

    fn choisir(&mut self, _titre: &str, _options: &[OptionChoix]) -> Result<usize, Interrompu> {
        Err(Interrompu)
    }

    fn sait_choisir(&self) -> bool {
        self.menus
    }

    fn poser_la_carte(&mut self, vue: Option<Value>) {
        self.cartes.push(vue);
    }
}

fn console_de(joueur: &Rc<RefCell<Joueur>>) -> Rc<RefCell<dyn Console>> {
    joueur.clone()
}

// --- Le faux MJ ----------------------------------------------------------------------------------------------------

fn texte(t: &str) -> Replique {
    Replique::Texte(t.to_string())
}

fn appel(nom: &str, arguments: Value) -> Replique {
    Replique::Appels(vec![(nom.to_string(), arguments)])
}

/// Un serveur en panne.
struct EnPanne;

impl Discuter for EnPanne {
    fn discuter(&self, _messages: &[Value], _options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        Err(ErreurLLM::PasDeReponse("essai".into()))
    }
}

/// Ce que le LLM répond quand il adapte un univers qui colle déjà au cadre (`generation()` de test_amorce.py).
fn generation() -> Vec<Replique> {
    let mut script = vec![appel("retirer", json!({"retirer": []})); 3];
    script.extend(vec![appel("renommer", json!({"renommages": []})); 4]);
    script.push(appel("trier_parcours", json!({"retirer": [], "renommer": []})));
    script.push(appel("ajouter_parcours", json!({"parcours": []})));
    script
}

fn personnalite() -> Replique {
    crate::creation::tests::personnalite(&[])
}

/// L'amorce de test_amorce.py.
fn amorce_json() -> Value {
    json!({
        "passe": "Yuki a grandi dans les étages bas d'Osaka. Elle pirate pour payer les soins de sa mère.",
        "lieu": "Un comptoir à nouilles sous la voie rapide, à la tombée de la nuit.",
        "situation": "Un homme en costume pose une enveloppe devant elle : la dette est due ce soir.",
        "secret": "Tanaka travaille en réalité pour la corpo qui a rendu sa mère malade.",
        "soupcon": "La dette de sa mère a été rachetée trois fois en un an.",
        "coupable": "Tanaka ne travaille pas pour l'usurier qu'il dit servir.",
        "pnj": [{"identifiant": "mere_sato", "nom": "Emi Sato", "role": "Sa mère, malade",
                 "attitude": "L'aime, s'inquiète."},
                {"identifiant": "tanaka", "nom": "Tanaka", "role": "Recouvreur de dettes",
                 "attitude": "Poli, sans pitié."}],
        "fils": [{"identifiant": "dette_mere", "texte": "Racheter la dette de sa mère avant la fin du mois."}],
    })
}

fn appel_amorce(changements: Value) -> Replique {
    let mut arguments = amorce_json();
    for (cle, valeur) in changements.as_object().unwrap() {
        arguments[cle] = valeur.clone();
    }
    appel("amorcer_campagne", arguments)
}

fn derniere_demande(serveur: &ServeurScripte) -> String {
    let recus = serveur.recus.borrow();
    recus.last().unwrap().0.last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string()
}

fn systeme_de(jeu: &Jeu<'_>) -> String {
    jeu.table.messages[0]["content"].as_str().unwrap().to_string()
}

// --- Les parties ---------------------------------------------------------------------------------------------------

/// Les options d'une partie dans ce dossier de campagne, avec le budget des tests de la 0.3.
fn options(donnees: &Path, dossier: &Path) -> OptionsJeu {
    OptionsJeu {
        budget: Some(128),
        ..OptionsJeu::new(donnees, Campagne::new(dossier))
    }
}

fn nouveau<'a>(
    serveur: &'a dyn Discuter,
    joueur: &Rc<RefCell<Joueur>>,
    options: OptionsJeu,
) -> Result<Jeu<'a>, ErreurJeu> {
    Jeu::nouveau(serveur, &prompt_du_mj, console_de(joueur), options)
}

fn osaka() -> Choix {
    crate::generateur::tests::defaut("Cyberpunk", "Osaka 2091", "Osaka sous la pluie.", Some(2091))
}

/// `nouvelle_partie` de test_amorce.py : une nouvelle campagne à Osaka, le personnage créé sur place. La campagne
/// est le dossier `campagne` du dossier temporaire (les plans vus vont à côté).
fn nouvelle_partie<'a>(
    dossier: &DossierTemporaire,
    serveur: &'a ServeurScripte,
    joueur: &Rc<RefCell<Joueur>>,
) -> Jeu<'a> {
    let opts = OptionsJeu {
        choix: Some(osaka()),
        creer: true,
        ..options(
            &dossier.chemin().join("donnees"),
            &dossier.chemin().join("campagne"),
        )
    };
    nouveau(serveur, joueur, opts).unwrap()
}

fn reprise<'a>(serveur: &'a ServeurScripte, dossier: &Path, joueur: &Rc<RefCell<Joueur>>) -> Jeu<'a> {
    nouveau(serveur, joueur, options(&dossier.join("donnees"), dossier)).unwrap()
}

// --- test_jeu.py -----------------------------------------------------------------------------------------------------

#[test]
fn une_partie() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![
        texte("La pluie tombe sur la ruelle."),
        appel(
            "test_competence",
            json!({"competence": "Piratage", "difficulte": "normale"}),
        ),
        texte("La porte s'ouvre."),
    ]);
    let joueur = Joueur::new(&["", "etat", "Je pirate la porte.", "quitter"]);
    let opts = OptionsJeu {
        des: Some(Des::truques(&[30, 50])),
        ..options(dossier.chemin(), dossier.chemin())
    };
    nouveau(&serveur, &joueur, opts).unwrap().jouer().unwrap();
    let lu = joueur.borrow().texte();
    assert!(lu.contains("La pluie tombe sur la ruelle."));
    assert!(lu.contains("🎲 Piratage : 30 / 75 → réussite majeure") && lu.contains("La porte s'ouvre."));
    assert!(lu.contains("Kaito — jour 1")); // la commande etat, sans passer par le MJ
    assert_eq!(serveur.recus.borrow().len(), 4);
    assert_eq!(derniere_demande(&serveur), FIN_DE_SESSION); // le MJ range ses souvenirs avant la sauvegarde
    assert!(dossier.chemin().join("sauvegarde.json").is_file());
    assert!(lu.contains("Piratage 75 : jet 50")); // la fin de session tente de faire progresser la compétence
}

#[test]
fn la_campagne_reprend() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![
        texte("La ruelle."),
        appel(
            "noter_pnj",
            json!({"identifiant": "doc_mori", "nom": "Doc Mori", "role": "charcudoc", "attitude": "amical"}),
        ),
        texte("Mori te salue."),
        appel(
            "fin_scene",
            json!({"titre": "Chez Mori", "moments_forts": "Kaito rencontre Mori."}),
        ),
    ]);
    let joueur = Joueur::new(&["Je vais voir Mori.", "quitter"]);
    let opts = |des: &[u32]| OptionsJeu {
        des: Some(Des::truques(des)),
        ..options(dossier.chemin(), dossier.chemin())
    };
    let mut premiere = nouveau(&serveur, &joueur, opts(&[50])).unwrap();
    premiere.session().personnage.borrow_mut().pv -= 5;
    let suivant = premiere.session().moment.suivant();
    premiere.session_mut().moment = suivant;
    premiere.jouer().unwrap();
    let dits = joueur.borrow().dits.clone();
    assert!(dits.contains(&"📇 Doc Mori : amical".to_string()));
    assert!(dits.contains(&"📖 Souvenir : Chez Mori".to_string()));

    let serveur = ServeurScripte::new(vec![texte("Tu sors de chez Mori.")]);
    let joueur = Joueur::new(&["quitter"]);
    let mut seconde = nouveau(&serveur, &joueur, opts(&[50])).unwrap();
    seconde.jouer().unwrap();
    {
        let k = seconde.session().personnage.borrow();
        assert_eq!(k.pv, k.pv_max() - 5);
    }
    assert_eq!(seconde.session().moment.to_string(), "jour 1, nuit");
    assert!(
        joueur
            .borrow()
            .dits
            .contains(&"\nReprise de la campagne : jour 1, nuit.".to_string())
    );
    let recus = serveur.recus.borrow();
    let systeme = recus[0].0[0]["content"].as_str().unwrap();
    assert_eq!(recus[0].0[1]["content"], REPRISE);
    assert!(systeme.contains("Doc Mori (doc_mori)") && systeme.contains("Chez Mori"));
    assert!(!systeme.contains("Deux gangers l'attendent")); // l'embuscade n'ouvre que la campagne
}

// --- test_jeu_entree_sortie.py -----------------------------------------------------------------------------------------

/// Le profil d'un MJ qualifié, pour lancer une partie sans serveur réel.
fn profil() -> Profil {
    Profil::depuis_json(
        &json!({"empreinte": "pc", "date": "", "modele": "Essai", "fichier": "essai.gguf",
                                "reglages": {"contexte": 16384}, "budget_reflexion": 512}),
    )
    .unwrap()
}

#[test]
fn lancer_donne_la_console_au_jeu() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![texte("La ruelle.")]);
    let joueur = Joueur::new(&["quitter"]);
    let campagne = Campagne::nommee(dossier.chemin(), "essai");
    lancer_avec(
        &serveur,
        &profil(),
        dossier.chemin(),
        Lancement::reprise(campagne.clone()),
        console_de(&joueur),
    )
    .unwrap();
    let dits = joueur.borrow().dits.clone();
    assert_eq!(
        dits[0],
        "=== Néo-Tokyo 2087 ===\nTokyo, 2087 : mégacorporations, néons sous la pluie et implants au marché noir"
    );
    assert!(dits.contains(&"\nLa ruelle.".to_string()) && campagne.sauvegarde().is_file());
    assert_eq!(serveur.budgets.borrow()[0], Some(512)); // le budget du profil
}

#[test]
fn lancer_dit_par_la_console_donnee_quand_le_joueur_arrete_la_partie() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![texte("La ruelle.")]);
    let joueur = Joueur::new(&[]);
    let campagne = Campagne::nommee(dossier.chemin(), "essai");
    lancer_avec(
        &serveur,
        &profil(),
        dossier.chemin(),
        Lancement::reprise(campagne.clone()),
        console_de(&joueur),
    )
    .unwrap();
    assert_eq!(joueur.borrow().dits.last().unwrap(), "\nPartie interrompue.");
    assert!(campagne.sauvegarde().is_file()); // le jeu ferme proprement : la partie est sauvegardée
}

/// Un serveur du MJ déjà tombé quand la partie commence, qui redémarre ou non.
struct Tombe {
    script: ServeurScripte,
    arrete: bool,
    redemarre: bool,
}

impl Discuter for Tombe {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, delai: u64) -> Result<Value, ErreurLLM> {
        if self.arrete {
            return Err(ErreurLLM::PasDeReponse("connexion fermée".into()));
        }
        self.script.discuter(messages, options, delai)
    }
}

impl Relancer for Tombe {
    fn est_arrete(&mut self) -> bool {
        self.arrete
    }

    fn relancer(&mut self) -> Result<bool, ErreurLLM> {
        self.arrete = !self.redemarre;
        Ok(self.redemarre)
    }
}

/// Ce que lit le joueur, et ce que note le journal, quand le serveur du MJ est tombé.
fn partie_au_serveur_tombe(redemarre: bool) -> (String, Vec<(String, String)>) {
    let dossier = DossierTemporaire::new();
    let joueur = Rc::new(RefCell::new(ConsoleScriptee::new(&["quitter"])));
    let console: Rc<RefCell<dyn Console>> = joueur.clone();
    let tombe = Tombe {
        script: ServeurScripte::new(vec![texte("La ruelle.")]),
        arrete: true,
        redemarre,
    };
    let serveur = relance_dite(tombe, &console);
    let campagne = Campagne::nommee(dossier.chemin(), "essai");
    let lancement = Lancement::reprise(campagne);
    lancer_avec(
        &serveur,
        &profil(),
        dossier.chemin(),
        lancement,
        Rc::clone(&console),
    )
    .unwrap();
    let j = joueur.borrow();
    (j.texte(), j.notes.clone())
}

#[test]
fn le_serveur_du_mj_relance_la_partie_continue_sans_redemander_au_joueur() {
    let (dits, notes) = partie_au_serveur_tombe(true);
    let relance = dits.find("Le serveur du MJ s'est arrêté : le jeu le relance…");
    let narration = dits.find("La ruelle.");
    assert!(relance.is_some() && relance < narration, "{dits}");
    assert!(!dits.contains("Réessaie"));
    let mj: Vec<_> = notes.iter().filter(|(genre, _)| genre == "mj").collect();
    assert_eq!(mj.len(), 1, "{notes:?}");
    assert!(mj[0].1.contains("relancé"));
}

#[test]
fn le_serveur_du_mj_qui_ne_redemarre_pas_se_dit_au_joueur() {
    let (dits, notes) = partie_au_serveur_tombe(false);
    assert!(
        dits.contains("s'est arrêté et ne redémarre pas") && dits.contains("Réessaie"),
        "{dits}"
    );
    assert!(notes.iter().any(|(_, bilan)| bilan.contains("ne redémarre pas")));
}

#[test]
fn mj_charge_dit_par_la_console_donnee_qu_aucun_mj_n_est_qualifie() {
    let dossier = DossierTemporaire::new();
    let emplacements = Emplacements {
        donnees: dossier.chemin().to_path_buf(),
        moteur: dossier.chemin().join("llama-server.exe"),
        modeles: dossier.chemin().join("modeles"),
    };
    let joueur = Joueur::new(&[]);
    assert!(
        mj_charge(&emplacements, &mut *joueur.borrow_mut())
            .unwrap()
            .is_none()
    );
    assert!(joueur.borrow().dits[0].contains("Pas de MJ qualifié"));
    // et le lanceur n'en dit pas plus
    let joueur = Joueur::new(&[]);
    lancer(
        &emplacements,
        Lancement::reprise(Campagne::nommee(dossier.chemin(), "essai")),
        console_de(&joueur),
    )
    .unwrap();
    assert_eq!(joueur.borrow().dits.len(), 1);
    assert!(!Campagne::nommee(dossier.chemin(), "essai").dossier.exists());
}

#[test]
fn creer_un_personnage_abandonne_le_dit_par_la_console_donnee() {
    let dossier = DossierTemporaire::new();
    let emplacements = Emplacements {
        donnees: dossier.chemin().to_path_buf(),
        moteur: dossier.chemin().join("llama-server.exe"),
        modeles: dossier.chemin().join("modeles"),
    };
    let joueur = Joueur::new(&["q"]);
    let pret = creer_un_personnage(
        &emplacements,
        "Cyberpunk",
        DEBUTANT,
        false,
        &mut *joueur.borrow_mut(),
    )
    .unwrap();
    assert!(pret.is_none());
    assert_eq!(joueur.borrow().dits.last().unwrap(), "Création abandonnée.");
    // Avec le MJ, mais sans MJ qualifié : la raison est dite, rien n'est créé
    let joueur = Joueur::new(&[]);
    assert!(
        creer_un_personnage(
            &emplacements,
            "Cyberpunk",
            DEBUTANT,
            true,
            &mut *joueur.borrow_mut()
        )
        .unwrap()
        .is_none()
    );
    assert!(joueur.borrow().dits[0].contains("Pas de MJ qualifié"));
}

#[test]
fn le_banc_du_generateur_dit_par_la_console_donnee_qu_aucun_mj_n_est_qualifie() {
    let dossier = DossierTemporaire::new();
    let emplacements = Emplacements {
        donnees: dossier.chemin().to_path_buf(),
        moteur: dossier.chemin().join("llama-server.exe"),
        modeles: dossier.chemin().join("modeles"),
    };
    let joueur = Joueur::new(&[]);
    let maintenant = Horodatage::depuis_unix(0);
    lancer_banc_generateur(
        &emplacements,
        &banc_generateur::BUDGETS,
        &mut *joueur.borrow_mut(),
        maintenant,
    )
    .unwrap();
    let dits = joueur.borrow().dits.clone();
    assert!(dits.len() == 1 && dits[0].contains("Pas de MJ qualifié"));
    // Sans serveur du MJ, la qualification ne commence pas
    let joueur = Joueur::new(&[]);
    assert!(!qualifier_le_mj(&emplacements, &mut *joueur.borrow_mut(), maintenant).unwrap());
    assert!(joueur.borrow().dits[0].starts_with("Le serveur du MJ est introuvable : "));
}

#[test]
fn le_moteur_dit_qu_il_cree_l_univers_avant_la_longue_attente() {
    // La génération de l'univers dure des minutes : le joueur doit le lire avant qu'elle commence, pas après.
    let dossier = DossierTemporaire::new();
    let joueur = Joueur::new(&[]);
    let opts = OptionsJeu {
        choix: Some(crate::generateur::tests::defaut("Cyberpunk", "", "", None)),
        ..options(dossier.chemin(), &dossier.chemin().join("essai"))
    };
    assert!(nouveau(&EnPanne, &joueur, opts).is_err());
    let dits = joueur.borrow().dits.clone();
    assert!(dits.len() == 1 && dits[0].contains("crée l'univers") && dits[0].contains("minutes"));
}

#[test]
fn le_code_mene_le_combat_seulement_si_la_console_sait_poser_un_menu() {
    for menus in [true, false] {
        let dossier = DossierTemporaire::new();
        let serveur = ServeurScripte::new(Vec::new());
        let joueur = Joueur::new(&["quitter"]);
        joueur.borrow_mut().menus = menus;
        let mut jeu = nouveau(&serveur, &joueur, options(dossier.chemin(), dossier.chemin())).unwrap();
        jeu.jouer().unwrap();
        assert_eq!(jeu.session().combat_par_le_code, menus);
        let systeme = serveur.recus.borrow()[0].0[0]["content"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(systeme.contains("`fin_de_tour`"), !menus, "menus : {menus}");
    }
}

// --- test_fin.py : dans le jeu -----------------------------------------------------------------------------------------

/// Une partie dont la trame vient de se terminer (`partie_finie`).
fn partie_finie<'a>(
    dossier: &DossierTemporaire,
    serveur: &'a ServeurScripte,
    joueur: &Rc<RefCell<Joueur>>,
    type_: NomDeType,
) -> Jeu<'a> {
    let mut jeu = nouvelle_partie(dossier, serveur, joueur);
    let m = jeu.session_mut().monde.as_mut().unwrap();
    let mut t = trame::trame_de(m).unwrap();
    t.type_ = type_;
    t.acte = trame::nombre_d_actes(&t);
    t.reussies = 8;
    t.fin = Some(trame::Fin {
        finale_reussie: true,
        jour: 30,
        mort: None,
        nom: Some("triomphe".into()),
    });
    trame::ranger(m, &t);
    jeu
}

fn script_de_fin(suite: &[&str]) -> ServeurScripte {
    let mut script = generation();
    script.push(personnalite());
    script.push(appel_amorce(json!({})));
    script.extend(suite.iter().map(|t| texte(t)));
    ServeurScripte::new(script)
}

fn gardes(donnees: &Path) -> Vec<Predefini> {
    personnages::lister(donnees, Some("Cyberpunk"))
        .into_iter()
        .filter(|p| p.fichier.is_some())
        .collect()
}

#[test]
fn arreter_garde_le_personnage_et_ferme_la_campagne() {
    let dossier = DossierTemporaire::new();
    let serveur = script_de_fin(&[]);
    let joueur = Joueur::new(&["tout", "", "", "", "n"]);
    let mut partie = partie_finie(&dossier, &serveur, &joueur, NomDeType::Standard);
    assert!(partie.apres_la_fin().unwrap());
    let lu = joueur.borrow().texte();
    assert!(lu.contains("=== Fin de la campagne : triomphe ==="));
    assert!(lu.contains("il repartira aguerri (200 points personnels"));
    let gardes = gardes(&dossier.chemin().join("donnees"));
    assert_eq!(gardes.len(), 1);
    assert!(gardes[0].nom() == "Yuki Sato" && gardes[0].cran() == crate::personnage::AGUERRI);
    let joueur = Joueur::new(&["quitter"]);
    let serveur = ServeurScripte::new(Vec::new());
    reprise(&serveur, &dossier.chemin().join("campagne"), &joueur)
        .jouer()
        .unwrap();
    assert_eq!(
        joueur.borrow().dits,
        ["Cette campagne est terminée (triomphe). Yuki Sato attend dans le menu Personnages."]
    );
}

#[test]
fn continuer_ouvre_une_nouvelle_trame() {
    let dossier = DossierTemporaire::new();
    let serveur = script_de_fin(&[]);
    let joueur = Joueur::new(&["tout", "", "", "", "o"]);
    let mut partie = partie_finie(&dossier, &serveur, &joueur, NomDeType::Standard);
    let ancien = trame::trame_de(partie.session().monde.as_ref().unwrap())
        .unwrap()
        .antagoniste;
    assert!(!partie.apres_la_fin().unwrap());
    assert!(
        joueur
            .borrow()
            .dits
            .last()
            .unwrap()
            .contains("un nouvel adversaire se prépare")
    );
    let m = partie.session().monde.as_ref().unwrap();
    let t = trame::trame_de(m).unwrap();
    assert!(!trame::finie(&t) && t.prochaine > 11); // au moins le jour 1 + 11
    assert_eq!(m.autres["trames_passees"].as_array().unwrap().len(), 1);
    let maitres: BTreeSet<&String> = m.quartiers.values().map(|q| &q.maitre).collect();
    assert!(t.antagoniste != ancien || maitres.len() == 1);
    assert!(!partie.apres_la_fin().unwrap()); // la question ne revient pas
    assert!(gardes(&dossier.chemin().join("donnees")).is_empty());
}

#[test]
fn une_campagne_sans_fin_continue_d_office() {
    let dossier = DossierTemporaire::new();
    let serveur = script_de_fin(&[]);
    let joueur = Joueur::new(&["tout", "", "", ""]);
    let mut partie = partie_finie(&dossier, &serveur, &joueur, NomDeType::SansFin);
    assert!(!partie.apres_la_fin().unwrap());
    assert!(!trame::finie(
        &trame::trame_de(partie.session().monde.as_ref().unwrap()).unwrap()
    ));
    assert!(
        !joueur
            .borrow()
            .dits
            .iter()
            .any(|l| l.contains("Continuer dans ce monde"))
    );
}

#[test]
fn la_mort_a_son_epilogue() {
    let dossier = DossierTemporaire::new();
    let serveur = script_de_fin(&["Yuki tombe sous la pluie d'Osaka."]);
    let joueur = Joueur::new(&["tout", "", "", ""]);
    let mut partie = partie_finie(&dossier, &serveur, &joueur, NomDeType::Standard);
    {
        let m = partie.session_mut().monde.as_mut().unwrap();
        let mut t = trame::trame_de(m).unwrap();
        t.fin = None; // la trame n'était pas finie
        trame::ranger(m, &t);
        let mut k = partie.session().personnage.borrow_mut();
        k.etat = Etat::Mort;
        k.points_destin = 0;
    }
    partie.epilogue_de_mort().unwrap();
    let t = trame::trame_de(partie.session().monde.as_ref().unwrap()).unwrap();
    assert_eq!(t.fin.unwrap().nom.as_deref(), Some("mort"));
    assert!(
        joueur
            .borrow()
            .dits
            .iter()
            .any(|l| l.contains("Yuki tombe sous la pluie"))
    );
    let demande = derniere_demande(&serveur);
    assert!(
        demande.contains("[Épilogue]") && demande.contains("'fin': 'mort'"),
        "{demande}"
    );
    partie.epilogue_de_mort().unwrap(); // la fin est déjà dite : rien de plus
    assert_eq!(
        joueur
            .borrow()
            .dits
            .iter()
            .filter(|l| l.contains("Yuki tombe"))
            .count(),
        1
    );
}

// --- test_amorce.py : dans le jeu --------------------------------------------------------------------------------------

#[test]
fn une_nouvelle_campagne_a_son_amorce() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([
        personnalite(),
        appel_amorce(json!({"lieu": "Un parking désert."})),
        appel_amorce(json!({})),
        texte("La pluie tombe sur Osaka."),
    ]);
    let serveur = ServeurScripte::new(script);
    // tout proposer, valider le personnage, laisser piocher un plan, en demander un autre, le garder
    let joueur = Joueur::new(&["tout", "", "", "r", "", "quitter"]);
    let mut partie = nouvelle_partie(&dossier, &serveur, &joueur);
    let plans: Vec<String> = joueur
        .borrow()
        .dits
        .iter()
        .filter(|l| l.starts_with("\nPlan : "))
        .map(|l| l.split('\n').nth(1).unwrap().to_string())
        .collect();
    assert!(plans.len() == 2 && plans[0] != plans[1] && plans.iter().all(|p| p.contains("Complication : ")));
    assert!(dossier.chemin().join(PLANS_VUS).is_file()); // les plans piochés sont retenus, à côté des campagnes
    assert!(partie.table.scene.contains("comptoir à nouilles") && !partie.table.scene.contains("parking"));
    assert!(systeme_de(&partie).contains("comptoir à nouilles")); // le MJ connaît la scène d'ouverture
    assert!(partie.session().memoire.pnj["tanaka"].nom.contains("Tanaka"));
    assert!(
        dossier
            .chemin()
            .join("campagne")
            .join("sauvegarde.json")
            .is_file()
    ); // sauvegardée dès la création
    partie.jouer().unwrap();
    // À la reprise : plus de scène écrite, la mémoire dit d'où on vient
    let serveur = ServeurScripte::new(Vec::new());
    let joueur = Joueur::new(&["quitter"]);
    let suite = reprise(&serveur, &dossier.chemin().join("campagne"), &joueur);
    assert!(
        suite.reprise
            && suite.session().personnage.borrow().nom == "Yuki Sato"
            && suite.table.scene.is_empty()
    );
    assert!(systeme_de(&suite).contains("Avant la campagne"));
}

#[test]
fn l_idee_du_joueur_sert_de_plan() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), appel_amorce(json!({})), texte("La pluie tombe.")]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "Yuki se réveille dans une clinique inconnue.", ""]);
    nouvelle_partie(&dossier, &serveur, &joueur);
    assert!(derniere_demande(&serveur).contains("clinique inconnue"));
    assert!(
        joueur
            .borrow()
            .dits
            .iter()
            .any(|l| l.contains("Plan : Yuki se réveille") && !l.contains("Complication"))
    );
}

#[test]
fn sans_amorce_valide_le_mj_ouvre_seul() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), texte("Hmm."), texte("Hmm.")]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", ""]);
    let partie = nouvelle_partie(&dossier, &serveur, &joueur);
    assert!(partie.session().memoire.pnj.is_empty());
    // Le joueur sait pourquoi : la raison du refus est dite
    assert!(joueur.borrow().dits.iter().any(|l| {
        l.contains("ouvrira la campagne lui-même")
            && l.contains("tu n'as pas appelé l'outil amorcer_campagne")
    }));
    // Le MJ ouvre sur le plan, avec les lieux du quartier et qui les tient, et la consigne de n'en pas inventer (#109)
    let scene = &partie.table.scene;
    assert!(scene.starts_with("Le plan de départ de la campagne : "));
    let monde = partie
        .session()
        .monde
        .as_ref()
        .expect("une campagne neuve a son monde");
    assert!(scene.contains(&format!("dans le quartier {}", monde.ici)));
    let vus = lieux::decrire(monde);
    assert!(!vus.is_empty());
    for v in &vus {
        assert!(scene.contains(&format!("- {} : {}, {}", v.lieu, v.tenancier, v.role)));
    }
    assert!(scene.contains("ne nomme aucun autre lieu") && scene.contains("`noter_pnj`"));
    // Et la scène part bien au MJ, dans son prompt
    assert!(systeme_de(&partie).contains(scene.as_str()));
}

#[test]
fn la_scene_de_secours_s_adapte_au_monde() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), texte("Hmm."), texte("Hmm.")]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", ""]);
    let mut partie = nouvelle_partie(&dossier, &serveur, &joueur);
    // Un quartier dont le joueur ne connaît aucun lieu : la rue, sans lieu nommé
    let s = &mut partie.table.session;
    if let Some(m) = s.monde.as_mut() {
        m.ici = "Nulle part".into();
    }
    let scene = scene_de_secours("Un témoin noyé.", s);
    assert!(scene.starts_with("Le plan de départ de la campagne : Un témoin noyé."));
    assert!(scene.contains("dans le quartier Nulle part") && scene.contains("n'y nomme aucun lieu"));
    // Sans monde : le plan seul
    s.monde = None;
    assert_eq!(
        scene_de_secours("Un témoin noyé.", s),
        "Le plan de départ de la campagne : Un témoin noyé."
    );
}

#[test]
fn la_mort_s_accorde() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), appel_amorce(json!({}))]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "", ""]);
    let mut partie = nouvelle_partie(&dossier, &serveur, &joueur);
    {
        let mut k = partie.session().personnage.borrow_mut();
        assert!(k.sexe == "femme" || k.sexe == "homme");
        k.sexe = "femme".into();
        k.etat = Etat::Mort; // la 0.3 remplaçait `mort()` : ici, elle est vraiment morte
        k.points_destin = 0;
    }
    partie.jouer().unwrap();
    assert!(
        joueur
            .borrow()
            .dits
            .iter()
            .any(|l| l.contains("Yuki Sato est morte."))
    );
    assert!(partie.session().memoire.souvenirs[0].contains(amorce::TITRE));
}

// --- test_monde.py, test_creation.py, test_trame_campagne.py : une nouvelle campagne ---------------------------------

#[test]
fn une_nouvelle_campagne_a_sa_carte() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([
        appel(
            "proposer_personnage",
            json!({"nom": "Yuki Sato", "motivation": "m", "lien": "l", "defaut": "d", "allure": "a"}),
        ),
        texte("La pluie tombe sur Osaka."),
    ]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "", "carte", "quitter"]);
    nouvelle_partie(&dossier, &serveur, &joueur).jouer().unwrap();
    let lu = joueur.borrow().texte();
    assert!(lu.contains("← tu es ici") && lu.contains("Les factions :"));
    assert!(lu.contains("« carte » : qui tient quoi"));
    let campagne = dossier.chemin().join("campagne");
    let sauvegarde: Value =
        serde_json::from_str(&std::fs::read_to_string(campagne.join("sauvegarde.json")).unwrap()).unwrap();
    assert_eq!(sauvegarde["monde"]["districts"].as_object().unwrap().len(), 6);
    assert_eq!(sauvegarde["monde"]["factions"].as_object().unwrap().len(), 8);
    let serveur = ServeurScripte::new(vec![texte("On reprend.")]);
    let suite = reprise(&serveur, &campagne, &Joueur::new(&["quitter"]));
    assert_eq!(
        suite.session().monde.as_ref().unwrap().vers_json(),
        sauvegarde["monde"]
    );
}

#[test]
fn une_nouvelle_campagne_cree_son_personnage() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), texte("La pluie tombe sur Osaka.")]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "", "quitter"]);
    let mut partie = nouvelle_partie(&dossier, &serveur, &joueur);
    assert_eq!(partie.session().personnage.borrow().nom, "Yuki Sato");
    partie.jouer().unwrap();
    let ecrit = std::fs::read_to_string(dossier.chemin().join("campagne").join("sauvegarde.json")).unwrap();
    let sauvegarde: Value = serde_json::from_str(&ecrit).unwrap();
    assert_eq!(sauvegarde["personnage"]["nom"], "Yuki Sato");
}

#[test]
fn une_nouvelle_campagne_a_sa_trame() {
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([
        personnalite(),
        appel_amorce(json!({})),
        texte("La pluie tombe sur Osaka."),
    ]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "", "", "pistes", "quitter"]);
    let mut partie = nouvelle_partie(&dossier, &serveur, &joueur);
    let amorce = amorce_json();
    let t = trame::trame_de(partie.session().monde.as_ref().unwrap()).unwrap();
    assert!(
        t.type_ == NomDeType::Standard
            && partie
                .session()
                .monde
                .as_ref()
                .unwrap()
                .factions
                .contains_key(&t.antagoniste)
    );
    assert_eq!(
        t.secret,
        [&amorce["soupcon"], &amorce["coupable"], &amorce["secret"]].map(|v| v.as_str().unwrap())
    );
    // la demande d'amorce nomme l'antagoniste
    assert!(
        derniere_demande(&serveur).contains(&format!("L'antagoniste de la campagne : {}", t.antagoniste))
    );
    let systeme = systeme_de(&partie);
    assert!(
        systeme.contains("### La trame (pour toi seul)")
            && systeme.contains(amorce["soupcon"].as_str().unwrap())
    );
    // ni dans la scène, ni dans la mémoire
    assert!(!systeme.contains(amorce["secret"].as_str().unwrap()));
    assert!(!systeme.contains(amorce["coupable"].as_str().unwrap()));
    partie.jouer().unwrap();
    let lu = joueur.borrow().texte();
    assert!(lu.contains("Aucune piste pour l'instant.") && lu.contains("« pistes » : tes indices"));
    let campagne = dossier.chemin().join("campagne");
    let sauvegarde: Value =
        serde_json::from_str(&std::fs::read_to_string(campagne.join("sauvegarde.json")).unwrap()).unwrap();
    assert_eq!(sauvegarde["monde"]["trame"]["secret"][2], amorce["secret"]);
    let serveur = ServeurScripte::new(Vec::new());
    let suite = reprise(&serveur, &campagne, &Joueur::new(&["quitter"]));
    assert!(systeme_de(&suite).contains("### La trame (pour toi seul)"));
}

// --- test_generateur.py et test_adaptation.py : dans le jeu ------------------------------------------------------------

#[test]
fn une_partie_dans_un_univers_genere() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![texte("La pluie acide.")]);
    let joueur = Joueur::new(&["quitter"]);
    let opts = OptionsJeu {
        choix: Some(crate::generateur::tests::defaut(
            "Cyberpunk",
            "Osaka 2091",
            "",
            None,
        )),
        ..options(dossier.chemin(), dossier.chemin())
    };
    let mut partie = nouveau(&serveur, &joueur, opts).unwrap();
    assert_eq!(partie.session().univers.nom, "Osaka 2091");
    assert!(Campagne::new(dossier.chemin()).univers().is_file());
    partie.jouer().unwrap();
    // Au lancement suivant, sans choix : la campagne reprend dans son propre univers
    let serveur = ServeurScripte::new(vec![texte("Tu reprends.")]);
    let suite = reprise(&serveur, dossier.chemin(), &Joueur::new(&["quitter"]));
    assert_eq!(suite.session().univers.nom, "Osaka 2091");
}

#[test]
fn sans_netrunner_pas_encore_de_personnage() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(Vec::new());
    let opts = OptionsJeu {
        choix: Some(crate::generateur::tests::defaut("Fantasy", "", "", None)),
        ..options(dossier.chemin(), dossier.chemin())
    };
    match nouveau(&serveur, &Joueur::new(&[]), opts) {
        Err(ErreurJeu::SansPersonnage(message)) => assert!(message.contains("étape suivante"), "{message}"),
        Err(autre) => panic!("{autre}"),
        Ok(_) => panic!("Kaito n'a pas de Netrunner en Fantasy"),
    }
}

#[test]
fn les_choix_d_une_nouvelle_campagne() {
    // les arguments du jeu de la 0.3 : le genre, le nom, le cadre ; un genre inconnu est refusé
    let mut nouvelle = NouvelleCampagne::new("osaka", "Cyberpunk");
    nouvelle.univers = "Osaka".into();
    nouvelle.cadre = "Osaka, 2091".into();
    let choix = choix_de(&nouvelle).unwrap();
    assert!(choix.cadre == "Osaka, 2091" && choix.nom == "Osaka" && choix.genre == "Cyberpunk");
    // sans nom d'univers, celui du genre ; le cadre et l'année du joueur ne se perdent pas
    let sans_nom = NouvelleCampagne {
        univers: String::new(),
        annee: Some(2091),
        ..nouvelle.clone()
    };
    let choix = choix_de(&sans_nom).unwrap();
    assert!(choix.nom == "Cyberpunk" && choix.cadre == "Osaka, 2091" && choix.annee == Some(2091));
    nouvelle.surprends_moi = true; // le MJ propose le nom et le cadre : ceux donnés sont ignorés
    assert_eq!(choix_de(&nouvelle).unwrap().nom, "Cyberpunk");
    assert!(matches!(
        choix_de(&NouvelleCampagne::new("x", "Western")),
        Err(ErreurJeu::Generateur(ErreurGenerateur::Choix(_)))
    ));
    let mut fantasy = NouvelleCampagne::new("x", "Fantasy");
    fantasy.magie = Some(false); // la magie fait partie du genre : il décide
    assert!(choix_de(&fantasy).unwrap().magie);
    let mut sombre = NouvelleCampagne::new("x", "Cyberpunk");
    sombre.ton = Some("n'importe quoi".into());
    assert!(choix_de(&sombre).is_err());
}

#[test]
fn une_nouvelle_campagne_refuse_un_nom_pris_ou_illisible() {
    let dossier = DossierTemporaire::new();
    let emplacements = Emplacements {
        donnees: dossier.chemin().to_path_buf(),
        moteur: dossier.chemin().join("llama-server.exe"),
        modeles: dossier.chemin().join("modeles"),
    };
    let reglages = ReglagesDeCombat::default();
    let joueur = Joueur::new(&[]);
    let refus = nouvelle_campagne(
        &emplacements,
        &NouvelleCampagne::new("", "Cyberpunk"),
        reglages,
        console_de(&joueur),
    );
    assert!(matches!(refus, Err(ErreurJeu::Refus(m)) if m.contains("40 caractères")));
    let osaka = Campagne::nommee(dossier.chemin(), "osaka");
    osaka.ouvrir().unwrap();
    std::fs::write(osaka.univers(), "{}").unwrap();
    let refus = nouvelle_campagne(
        &emplacements,
        &NouvelleCampagne::new("osaka", "Cyberpunk"),
        reglages,
        console_de(&joueur),
    );
    assert!(matches!(refus, Err(ErreurJeu::Refus(m)) if m == "La campagne « osaka » existe déjà."));
    // Sans MJ qualifié : rien n'est écrit
    nouvelle_campagne(
        &emplacements,
        &NouvelleCampagne::new("kobe", "Cyberpunk"),
        reglages,
        console_de(&joueur),
    )
    .unwrap();
    assert!(!Campagne::nommee(dossier.chemin(), "kobe").dossier.exists());
    assert!(joueur.borrow().dits[0].contains("Pas de MJ qualifié"));
}

fn nommer(nom: &str, cadre: &str) -> Replique {
    appel(
        "nommer_univers",
        json!({"nom": nom, "cadre": cadre, "annee": 2088}),
    )
}

#[test]
fn surprends_moi_garder_ou_relancer() {
    let choix = crate::generateur::tests::defaut("Horreur", "", "", None);
    let serveur = ServeurScripte::new(vec![
        nommer("Arkham", "Arkham, 1925. Le brouillard ne se lève plus."),
        nommer("Salem", "Salem, 1692. Les procès commencent."),
    ]);
    let joueur = Joueur::new(&["n", "o"]);
    let garde = surprendre(&serveur, &choix, Some(128), &mut *joueur.borrow_mut())
        .unwrap()
        .unwrap();
    assert_eq!(
        (garde.nom.as_str(), garde.cadre.as_str()),
        ("Salem", "Salem, 1692. Les procès commencent.")
    );
    assert!(
        serveur.recus.borrow()[1].0.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("Arkham, 1925")
    );
    let joueur = Joueur::new(&["q"]);
    let serveur = ServeurScripte::new(vec![nommer("Arkham", "Arkham, 1925.")]);
    assert!(
        surprendre(&serveur, &choix, Some(128), &mut *joueur.borrow_mut())
            .unwrap()
            .is_none()
    );
}

#[test]
fn une_campagne_generee_et_adaptee() {
    use crate::generateur::tests::{ajouter, renommer, retirer, trier};
    let dossier = DossierTemporaire::new();
    let choix = crate::generateur::tests::defaut(
        "Cyberpunk",
        "Osaka 2091",
        "Osaka sous la pluie acide.",
        Some(2091),
    );
    let coursier = json!({
        "nom": "Passeur de données", "description": "Il transporte des données trop sensibles pour le Net. Les \
        corpos le paient bien et l'oublient vite. Il est rapide et discret, mais il ne survit pas à une vraie \
        fusillade.",
        "competences": ["Conduite", "Esquive", "Vigilance", "Athlétisme", "Infiltration", "Réseau", "Arnaque",
                        "Piratage"],
        "equipement": {"armes": ["Pistolet léger", "rien"], "armures": ["Veston doublé"], "implants": ["Port neural"],
                       "objets": ["une puce chiffrée", "un téléphone jetable", "un contact chez un fixer"]},
    });
    let serveur = ServeurScripte::new(vec![
        retirer(&[]),
        retirer(&[]),
        retirer(&[]),
        renommer(&[("Pistolet silencieux", "Pistolet à silencieux")]),
        renommer(&[("Veste renforcée", "Veston doublé")]),
        renommer(&[("Neuroport", "Port neural")]),
        renommer(&[]),
        trier(&[], &[("Netrunner", "Coureur de réseau")]),
        ajouter(&[coursier]),
        texte("La pluie acide ronge les néons d'Osaka."), // la première scène
    ]);
    let joueur = Joueur::new(&["quitter"]);
    let opts = OptionsJeu {
        choix: Some(choix),
        ..options(dossier.chemin(), dossier.chemin())
    };
    let mut partie = nouveau(&serveur, &joueur, opts).unwrap();
    {
        let s = partie.session();
        let k = s.personnage.borrow();
        assert_eq!(k.parcours, "Coureur de réseau"); // Kaito suit son parcours renommé
        assert_eq!(s.joueur().unwrap().armure.as_ref().unwrap().nom, "Veston doublé");
        assert_eq!(k.implants[0]["nom"], "Port neural");
    }
    let lu = joueur.borrow().texte();
    assert!(lu.contains("Les armures : Veste renforcée → Veston doublé"));
    assert!(lu.contains("Nouveau parcours : Passeur de données"));
    let ecrit: Value =
        serde_json::from_str(&std::fs::read_to_string(Campagne::new(dossier.chemin()).univers()).unwrap())
            .unwrap();
    assert_eq!(ecrit["origines"]["Coureur de réseau"], "Netrunner");
    partie.jouer().unwrap();
    let serveur = ServeurScripte::new(vec![texte("Tu reprends.")]);
    let suite = reprise(&serveur, dossier.chemin(), &Joueur::new(&["quitter"]));
    assert_eq!(suite.session().univers.nom_local("Neuroport"), "Port neural");
}

// --- test_personnages.py : dans le jeu ---------------------------------------------------------------------------------

fn partie_avec<'a>(
    dossier: &DossierTemporaire,
    serveur: &'a ServeurScripte,
    joueur: &Rc<RefCell<Joueur>>,
    predefini: Predefini,
) -> Jeu<'a> {
    let opts = OptionsJeu {
        choix: Some(osaka()),
        creer: true,
        predefini: Some(predefini),
        ..options(dossier.chemin(), dossier.chemin())
    };
    nouveau(serveur, joueur, opts).unwrap()
}

#[test]
fn une_campagne_avec_un_personnage_predefini() {
    // Le LLM veut retirer le Netrunner : le métier du personnage est gardé quand même
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script[7] = appel(
        "trier_parcours",
        json!({"retirer": ["Netrunner"], "renommer": []}),
    );
    script.push(appel_amorce(json!({})));
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["", ""]);
    let jouee = partie_avec(&dossier, &serveur, &joueur, personnages::kaito());
    assert_eq!(jouee.session().personnage.borrow().nom, "Kaito");
    assert!(jouee.session().univers.parcours.contains_key("Netrunner"));
    let dits = joueur.borrow().dits.clone();
    assert!(dits.iter().any(|l| l.contains("=== Ton personnage ===")));
    assert!(!dits.iter().any(|l| l.contains("Création de ton personnage"))); // pas de création guidée
}

#[test]
fn un_personnage_qui_ne_convient_pas_est_recree() {
    let dossier = DossierTemporaire::new();
    let mage = Predefini {
        parcours: "Mage de bataille".into(),
        ..personnages::kaito()
    };
    let mut script = generation();
    script.extend([texte("Hmm."), texte("Hmm.")]);
    let serveur = ServeurScripte::new(script);
    // il ne peut pas vivre ici : création guidée (« tout », sexe, les quatre lignes, l'allure, valider), puis l'amorce
    let joueur = Joueur::new(&["tout", "f", "Yuki", "Sa dette", "Sa mère", "Curieuse", "", "", ""]);
    let jouee = partie_avec(&dossier, &serveur, &joueur, mage);
    assert_eq!(jouee.session().personnage.borrow().nom, "Yuki");
    assert!(
        joueur
            .borrow()
            .dits
            .iter()
            .any(|l| l.contains("ne peut pas vivre dans cet univers"))
    );
}

// --- test_carte.py et test_habillages.py : le jeu publie les cartes ---------------------------------------------------

#[test]
fn le_jeu_publie_la_carte_avant_chaque_saisie() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![texte("La ruelle."), texte("Le MJ répond.")]);
    let joueur = Joueur::new(&["Je regarde autour de moi.", "quitter"]);
    let opts = OptionsJeu {
        des: Some(Des::truques(&[30, 50])),
        ..options(dossier.chemin(), dossier.chemin())
    };
    nouveau(&serveur, &joueur, opts).unwrap().jouer().unwrap();
    let cartes = joueur.borrow().cartes.clone();
    assert_eq!(cartes.len(), 2); // avant la première saisie, puis après l'action du joueur
    assert!(
        cartes
            .iter()
            .all(|v| v.as_ref().is_none_or(|v| v.get("quartiers").is_some()))
    );
    assert!(
        cartes
            .iter()
            .all(|v| v.as_ref().is_none_or(|v| v["habillage"] == "neon"))
    ); // Néo-Tokyo : du Cyberpunk
}

#[test]
fn une_carte_habillee_porte_l_habillage_du_genre() {
    // une nouvelle campagne a un monde : la carte publiée a l'habillage de son genre
    let dossier = DossierTemporaire::new();
    let mut script = generation();
    script.extend([personnalite(), texte("La pluie tombe sur Osaka.")]);
    let serveur = ServeurScripte::new(script);
    let joueur = Joueur::new(&["tout", "", "", "quitter"]);
    nouvelle_partie(&dossier, &serveur, &joueur).jouer().unwrap();
    let cartes = joueur.borrow().cartes.clone();
    let vue = cartes[0].as_ref().unwrap();
    assert!(vue.get("quartiers").is_some() && vue["habillage"] == "neon");
}

#[test]
fn une_sauvegarde_etrange_n_arrete_pas_la_partie() {
    // Un monde qui ne tient pas debout (un district sans ses quartiers) : la 0.3 publiait « pas de carte » ; la carte
    // du moteur ne manque jamais, elle montre ce qu'elle trouve. Dans les deux cas, la partie continue.
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![texte("La ruelle.")]);
    let joueur = Joueur::new(&["quitter"]);
    let opts = OptionsJeu {
        des: Some(Des::truques(&[30, 50])),
        ..options(dossier.chemin(), dossier.chemin())
    };
    let mut partie = nouveau(&serveur, &joueur, opts).unwrap();
    let etrange =
        json!({"districts": {"X": ["A"]}, "quartiers": {}, "factions": {}, "reputation": {}, "ici": "A"});
    partie.session_mut().monde = Some(Monde::depuis_json(&etrange).unwrap());
    partie.jouer().unwrap();
    assert_eq!(joueur.borrow().cartes.len(), 1);
    assert!(joueur.borrow().texte().contains("=== Fin de session ==="));
}

// --- test_combat_partie.py et test_habillages.py : le jeu mène un combat à pied --------------------------------------

/// `session` de test_outils.py : Kaito à Néo-Tokyo, des dés truqués, l'Arasaka en main et la veste renforcée.
fn session_kaito(des: &[u32]) -> Session {
    let univers = crate::univers::tests::cyberpunk();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &crate::univers::tests::fiche_kaito())
        .unwrap();
    let options = OptionsSession {
        arme: Some("Pistolet lourd Arasaka".into()),
        armure: Some("Veste renforcée".into()),
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, kaito, Des::truques(des), options).unwrap()
}

/// Kaito contre un ganger, dans une session où le code mène les combats à pied ; sur une carte nue, le ganger au
/// contact de Kaito (`combat_a_pied` de test_combat_partie.py).
fn combat_a_pied(des: &[u32]) -> Session {
    let mut s = session_kaito(des);
    s.combat_par_le_code = true;
    let r = s.appeler(
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "dexterite": 55}),
    );
    assert!(r.get("erreur").is_none(), "{r}");
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let pion =
        |s: &Session, id: &str| -> Pion { s.combat.as_ref().unwrap().pion(s.indice(id).unwrap()).unwrap() };
    let (joueur, ganger) = (pion(&s, JOUEUR), pion(&s, "ganger"));
    let carte = s.combat.as_mut().unwrap().carte.as_mut().unwrap();
    carte.terrain.clear();
    let ici = carte.position(&joueur).unwrap();
    let voisin = voisins(ici).into_iter().find(|v| carte.dans(*v)).unwrap();
    carte.positions.insert(ganger, voisin);
    s
}

/// `jeu_minimal` : un jeu sans campagne ni MJ réel, juste de quoi mener un combat à pied.
fn jeu_minimal<'a>(s: Session, serveur: &'a ServeurScripte, script: &Rc<RefCell<Script>>) -> Jeu<'a> {
    let console: Rc<RefCell<dyn Console>> = script.clone();
    let dossier = std::env::temp_dir().join("aria-jeu-minimal");
    Jeu {
        console,
        table: Table::nouvelle(serveur, s, Some(512), &prompt_du_mj, OptionsTable::default()),
        campagne: Campagne::new(&dossier),
        format: Format::default(),
        reprise: false,
        hasard: Hasard::avec_graine(1),
        reglages_combat: ReglagesDeCombat::default(),
        donnees: dossier,
        pauses: false,
    }
}

fn victoire() -> ServeurScripte {
    ServeurScripte::new(vec![
        appel("fin_combat", json!({"moments_forts": "Kaito abat le ganger."})),
        texte("Le ganger s'effondre."),
    ])
}

#[test]
fn le_jeu_mene_un_combat_a_pied_quand_le_mj_vient_de_l_ouvrir() {
    let serveur = victoire();
    let script = Rc::new(RefCell::new(Script::new(&["Attaquer", "Ganger"])));
    let mut jeu = jeu_minimal(combat_a_pied(&[1]), &serveur, &script);
    jeu.combattre_a_pied().unwrap();
    assert!(jeu.session().combat.is_none());
    assert!(
        script
            .borrow()
            .lignes
            .join("\n")
            .contains("Le ganger s'effondre.")
    );
}

#[test]
fn le_jeu_ne_fait_rien_quand_le_combat_est_classique_ou_absent() {
    let serveur = ServeurScripte::new(Vec::new());
    let script = Rc::new(RefCell::new(Script::new(&[])));
    jeu_minimal(session_kaito(&[]), &serveur, &script)
        .combattre_a_pied()
        .unwrap();
    assert!(serveur.recus.borrow().is_empty());
}

#[test]
fn la_carte_du_combat_publiee_par_le_jeu_porte_l_habillage_du_genre() {
    let mut s = combat_a_pied(&[1]);
    s.univers.genre = "Post-apo".into();
    let serveur = victoire();
    let script = Rc::new(RefCell::new(Script::new(&["Attaquer", "Ganger"])));
    jeu_minimal(s, &serveur, &script).combattre_a_pied().unwrap();
    let vues = script.borrow().cartes.clone();
    assert_eq!(vues[0].as_ref().unwrap()["habillage"], "rouille");
    assert!(vues.last().unwrap().is_none());
}

// --- test_familles.py et test_banc.py : le vrai prompt du MJ ---------------------------------------------------------

// La place : le contexte de 16 384 jetons moins la réponse (PLAFOND_JETONS) et la réserve d'un tour. Le prompt de base
// (système + schémas d'outils) en prend une part, l'historique des échanges garde le reste. Mesuré le 2026-11-15
// (3,37 caractères par jeton) : socle seul 6 800 jetons, deux familles du MJ de 7 400 à 10 000, éteint 10 700.
const CARACTERES_PAR_JETON: f64 = 3.37;
const LIMITE: i64 = 16384 - crate::llm::PLAFOND_JETONS as i64 - crate::table::RESERVE_TOUR;
/// Un échange moyen : phrase du joueur, deux appels d'outils avec leurs résultats, 150 jetons de narration.
const ECHANGE: i64 = 500;

fn session_du_banc() -> Session {
    banc::nouvelle_session(1, banc::UNIVERS).unwrap()
}

fn longueur(texte: &str) -> usize {
    texte.chars().count()
}

/// Les jetons du prompt de base : le prompt système et les schémas des outils.
fn base(s: Session) -> i64 {
    let serveur = ServeurScripte::new(Vec::new());
    let options = OptionsTable {
        scene: "Une ruelle.".into(),
        ..OptionsTable::default()
    };
    let t = Table::nouvelle(&serveur, s, Some(512), &prompt_du_mj, options);
    let systeme = longueur(&systeme_de_table(&t));
    let schemas = longueur(&json_python(&Value::Array(t.session.schemas()), false));
    ((systeme + schemas) as f64 / CARACTERES_PAR_JETON) as i64
}

fn systeme_de_table(t: &Table<'_>) -> String {
    t.messages[0]["content"].as_str().unwrap().to_string()
}

#[test]
fn le_socle_laisse_la_place_a_au_moins_six_echanges() {
    // avant les familles : 195 jetons, un seul échange gardé
    assert!((LIMITE - base(session_du_banc())).div_euclid(ECHANGE) >= 6);
}

#[test]
fn deux_familles_du_mj_laissent_la_place_a_au_moins_un_echange() {
    // La pire paire, combat et commerce (9 980 jetons), n'en laisse qu'un ; les autres en laissent de 3 à 7. Elle ne
    // se rencontre guère : dès que le combat est imposé, le commerce se ferme.
    let fermees = session_du_banc().familles_fermees();
    for (i, a) in fermees.iter().enumerate() {
        for b in &fermees[i + 1..] {
            let mut s = session_du_banc();
            s.appeler("outils", json!({"famille": a}));
            s.appeler("outils", json!({"famille": b}));
            assert!((LIMITE - base(s)).div_euclid(ECHANGE) >= 1, "{a}, {b}");
        }
    }
}

/// Le faux serveur de `test_la_table_garde_une_dizaine_d_echanges_avec_le_socle` : il annonce la taille du prompt
/// au taux mesuré, et joue un jet puis une longue narration.
struct Mesureur;

impl Discuter for Mesureur {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        let schemas = Value::Array(options.outils.map(<[Value]>::to_vec).unwrap_or_default());
        let taille = longueur(&json_python(&Value::Array(messages.to_vec()), false))
            + longueur(&json_python(&schemas, false));
        let message = if messages.last().unwrap()["role"] == "user" {
            let arguments = json_python(
                &json!({"competence": "Discrétion", "difficulte": "normale",
                        "pourquoi": "Kaito se glisse entre les bennes."}),
                true,
            );
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": format!("c{}", messages.len()), "function": {"name": "test_competence", "arguments": arguments}}]})
        } else {
            json!({"role": "assistant", "content": "Le néon grésille sous la pluie acide. ".repeat(15)})
        };
        Ok(json!({"choices": [{"message": message}],
                  "usage": {"prompt_tokens": (taille as f64 / CARACTERES_PAR_JETON) as i64, "completion_tokens": 150}}))
    }
}

#[test]
fn la_table_garde_une_dizaine_d_echanges_avec_le_socle() {
    let options = OptionsTable {
        scene: "Une ruelle.".into(),
        ..OptionsTable::default()
    };
    let mut t = Table::nouvelle(&Mesureur, session_du_banc(), Some(512), &prompt_du_mj, options);
    for _ in 0..20 {
        t.tour("Je me glisse derrière les bennes pour voir la patrouille.")
            .unwrap();
    }
    assert!(t.messages.iter().filter(|m| m["role"] == "user").count() >= 6);
}

#[test]
fn le_prompt_dit_au_mj_de_donner_le_lieu_et_le_decor() {
    // `systeme(session())` de test_combat_partie.py : Kaito à Néo-Tokyo, le banc sans familles
    let univers = crate::univers::tests::cyberpunk();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &crate::univers::tests::fiche_kaito())
        .unwrap();
    let s = Session::nouvelle(univers, kaito, Des::truques(&[]), OptionsSession::default()).unwrap();
    let serveur = ServeurScripte::new(Vec::new());
    let t = Table::nouvelle(&serveur, s, Some(512), &prompt_du_mj, OptionsTable::default());
    let lu = systeme_de_table(&t);
    assert!(lu.contains("`lieu`") && lu.contains("`decor`"));
    assert!(lu.contains("« fortifié »") && lu.contains("« dégagé »"));
}

#[test]
fn le_prompt_branche_est_celui_du_mj() {
    // La table donne au prompt ce qu'elle sait : le prompt branché est `mj::prompt_systeme`, rempli avec la scène, et
    // un domaine que l'univers ne connaît pas ne l'arrête pas.
    let s = banc::nouvelle_session(1, banc::FANTASY).unwrap();
    let serveur = ServeurScripte::new(Vec::new());
    let options = OptionsTable {
        scene: "La forêt de Brume.".into(),
        ..OptionsTable::default()
    };
    let t = Table::nouvelle(&serveur, s, Some(512), &prompt_du_mj, options);
    let systeme = t.systeme();
    assert!(systeme.starts_with("Tu es le maître du jeu (MJ)") && systeme.contains("## Magie"));
    assert!(systeme.trim_end().ends_with("La forêt de Brume."));
    t.session.personnage.borrow_mut().domaines[0] = "Chronomancie".into();
    assert!(t.systeme().contains("## Magie"));
}

// --- Les relevés de la 0.3 -----------------------------------------------------------------------------------------------

fn empreinte(texte: &str) -> String {
    Sha256::digest(texte.as_bytes())
        .iter()
        .map(|o| format!("{o:02x}"))
        .collect()
}

fn replique(v: &Value) -> Replique {
    match v {
        Value::String(t) => Replique::Texte(t.clone()),
        Value::Array(liste) => Replique::Appels(
            liste
                .iter()
                .map(|a| (a[0].as_str().unwrap().to_string(), a[1].clone()))
                .collect(),
        ),
        autre => panic!("réplique illisible : {autre}"),
    }
}

/// Ce que le joueur a lu, comparable d'une version à l'autre : le dossier de la campagne devient « <campagne> », et
/// les compétences d'une même valeur sont rangées par nom (la 0.3 les sortait d'un `set`, dans un ordre qui change
/// d'un lancement à l'autre).
fn comparable(ligne: &str, dossier: &str) -> String {
    ligne
        .replace(dossier, "<campagne>")
        .split('\n')
        .map(|morceau| match morceau.strip_prefix("Compétences : ") {
            Some(liste) => {
                let mut competences: Vec<&str> = liste.split(", ").collect();
                competences.sort();
                format!("Compétences : {}", competences.join(", "))
            }
            None => morceau.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Les fichiers d'une campagne (et les plans vus, à côté) : leur empreinte, et le texte des petits.
fn fichiers(dossier: &Path) -> serde_json::Map<String, Value> {
    const PETITS: [&str; 6] = [
        "souvenirs.md",
        "pnj.md",
        "fils.md",
        "campagne.json",
        "plans_vus.json",
        "combat.md",
    ];
    let mut chemins: Vec<std::path::PathBuf> = std::fs::read_dir(dossier)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    chemins.push(dossier.parent().unwrap().join(PLANS_VUS));
    chemins.sort_by_key(|c| c.file_name().unwrap().to_string_lossy().to_string());
    let mut trouves = serde_json::Map::new();
    for chemin in chemins.into_iter().filter(|c| c.is_file()) {
        let nom = chemin.file_name().unwrap().to_string_lossy().to_string();
        let texte = campagne::lire_texte(&chemin).unwrap();
        let mut f = json!({"empreinte": empreinte(&texte)});
        if PETITS.contains(&nom.as_str()) {
            f["texte"] = Value::from(texte);
        }
        trouves.insert(nom, f);
    }
    trouves
}

/// Rejoue une partie d'un relevé et la compare à la 0.3.
fn rejouer_partie(nom: &str, k: usize, p: &Value, donnees: &Path, dossier: &Path) {
    let quoi = format!("{nom}, partie {k}");
    let serveur = ServeurScripte::new(p["script"].as_array().unwrap().iter().map(replique).collect());
    let entrees: Vec<&str> = p["entrees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    let joueur = Joueur::new(&entrees);
    let graine = |cle: &str| p[cle].as_i64().map(|g| Hasard::avec_graine(i128::from(g)));
    let choix = p["choix"].as_object().map(|c| {
        crate::generateur::tests::defaut(
            c["genre"].as_str().unwrap(),
            c["nom"].as_str().unwrap(),
            c["cadre"].as_str().unwrap(),
            c["annee"].as_i64(),
        )
    });
    let opts = OptionsJeu {
        des: Some(Des::avec_graine(i128::from(p["des"].as_i64().unwrap()))),
        hasard: graine("hasard"),
        hasard_du_guide: graine("guide"),
        choix,
        creer: p["creer"].as_bool().unwrap(),
        predefini: p["predefini"].as_str().map(|_| personnages::kaito()),
        ..options(donnees, dossier)
    };
    nouveau(&serveur, &joueur, opts).unwrap().jouer().unwrap();
    // Ce que le joueur a lu
    let lieu = dossier.display().to_string();
    let lus: Vec<String> = joueur
        .borrow()
        .journal
        .iter()
        .map(|l| comparable(l, &lieu))
        .collect();
    let attendus: Vec<String> = p["dits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| comparable(l.as_str().unwrap(), &lieu))
        .collect();
    for (i, (lu, attendu)) in lus.iter().zip(&attendus).enumerate() {
        assert_eq!(lu, attendu, "{quoi}, ligne {i}");
    }
    assert_eq!(lus.len(), attendus.len(), "{quoi} : nombre de lignes");
    // Les cartes publiées
    let cartes: Vec<Value> = joueur
        .borrow()
        .cartes
        .iter()
        .map(|v| {
            v.as_ref()
                .map_or(Value::Null, |v| Value::from(empreinte(&json_python(v, false))))
        })
        .collect();
    assert_eq!(Value::Array(cartes), p["cartes"], "{quoi} : les cartes");
    // Les requêtes au LLM
    let attendues = p["requetes"].as_array().unwrap();
    let recus = serveur.recus.borrow();
    for (r, ((messages, outils), attendue)) in recus.iter().zip(attendues).enumerate() {
        let systeme = messages.first().filter(|m| m["role"] == "system");
        let reste = if systeme.is_some() {
            &messages[1..]
        } else {
            &messages[..]
        };
        assert_eq!(
            systeme.map_or(Value::Null, |m| Value::from(empreinte(
                m["content"].as_str().unwrap()
            ))),
            attendue["systeme"],
            "{quoi}, requête {r} : le prompt système"
        );
        assert_eq!(
            json_python(&Value::Array(reste.to_vec()), false),
            json_python(&attendue["messages"], false),
            "{quoi}, requête {r}"
        );
        let noms: Option<Vec<Value>> = outils
            .as_ref()
            .map(|o| o.iter().map(|x| x["function"]["name"].clone()).collect());
        assert_eq!(
            noms.map(Value::Array).unwrap_or(Value::Null),
            attendue["outils"],
            "{quoi}, requête {r}"
        );
        assert_eq!(
            json!(serveur.budgets.borrow()[r]),
            attendue["budget"],
            "{quoi}, requête {r} : le budget"
        );
    }
    assert_eq!(recus.len(), attendues.len(), "{quoi} : nombre de requêtes");
    // Les fichiers écrits
    let ecrits = fichiers(dossier);
    let attendus = p["fichiers"].as_object().unwrap();
    assert_eq!(
        ecrits.keys().collect::<BTreeSet<_>>(),
        attendus.keys().collect::<BTreeSet<_>>(),
        "{quoi} : les fichiers"
    );
    for (fichier, attendu) in attendus {
        assert_eq!(ecrits[fichier]["texte"], attendu["texte"], "{quoi} : {fichier}");
        assert_eq!(
            ecrits[fichier]["empreinte"], attendu["empreinte"],
            "{quoi} : {fichier}"
        );
    }
}

fn rejouer_releve(releve: &str) {
    let r: Value = serde_json::from_str(releve).unwrap();
    let nom = r["nom"].as_str().unwrap();
    let racine = DossierTemporaire::new();
    let dossier = racine.chemin().join("campagnes").join(nom);
    if nom == "kobe" {
        let format = Format {
            type_: NomDeType::Contrat,
            cran: crate::personnage::AGUERRI.to_string(),
        };
        trame::ecrire_format(&Campagne::new(&dossier), &format).unwrap();
    }
    for (k, p) in r["parties"].as_array().unwrap().iter().enumerate() {
        rejouer_partie(nom, k, p, &racine.chemin().join("donnees"), &dossier);
    }
}

#[test]
fn une_partie_de_kaito_est_celle_de_la_0_3() {
    rejouer_releve(include_str!("../../tests/donnees/jeu/kaito.json"));
}

#[test]
fn une_nouvelle_campagne_est_celle_de_la_0_3() {
    rejouer_releve(include_str!("../../tests/donnees/jeu/osaka.json"));
}

#[test]
fn une_campagne_avec_un_personnage_pret_est_celle_de_la_0_3() {
    rejouer_releve(include_str!("../../tests/donnees/jeu/kobe.json"));
}

// --- La reprise d'un combat à pied interrompu (REGLES.md 7.8, #111) -------------------------------------------------

/// Un jeu sur cette session, dans cette campagne, avec une console qui choisit par indice et s'arrête quand elle n'a
/// plus de choix.
fn jeu_dans<'a>(
    s: Session,
    serveur: &'a ServeurScripte,
    console: &Rc<RefCell<ConsoleScriptee>>,
    campagne: &Path,
) -> Jeu<'a> {
    let console: Rc<RefCell<dyn Console>> = console.clone();
    Jeu {
        console,
        table: Table::nouvelle(serveur, s, Some(512), &prompt_du_mj, OptionsTable::default()),
        campagne: Campagne::new(campagne),
        format: Format::default(),
        reprise: false,
        hasard: Hasard::avec_graine(1),
        reglages_combat: ReglagesDeCombat::default(),
        donnees: campagne.to_path_buf(),
        pauses: false,
    }
}

#[test]
fn un_combat_a_pied_interrompu_reprend_au_meme_round() {
    let dossier = DossierTemporaire::new();
    let campagne = dossier.chemin().join("campagne");
    let serveur = ServeurScripte::new(Vec::new());
    // Au round 3, le ganger blessé : le joueur arrête la partie à son menu
    let mut s = combat_a_pied(&[]);
    {
        let combat = s.combat.as_mut().unwrap();
        combat.round = 3;
        let i = combat
            .combattants
            .iter()
            .position(|c| c.nom() == "Ganger")
            .unwrap();
        if let Fiche::Pnj(f) = &mut combat.combattants[i].fiche {
            f.pv = 4;
        }
    }
    let console = Rc::new(RefCell::new(ConsoleScriptee::default()));
    let mut jeu = jeu_dans(s, &serveur, &console, &campagne);
    assert!(matches!(jeu.combattre_a_pied(), Err(ErreurJeu::Interrompu(_))));
    jeu.sauvegarder().unwrap(); // ce que fait `jouer` quand le joueur arrête
    let sauvee: Value =
        serde_json::from_str(&std::fs::read_to_string(campagne.join("sauvegarde.json")).unwrap()).unwrap();
    assert_eq!(sauvee["combat"]["round"], 3);
    let ids: Vec<&str> = sauvee["combat"]["combattants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["identifiant"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["joueur", "ganger"]);
    drop(jeu);

    // La reprise : le combat est rouvert tel quel, au tour du joueur, mené par le code
    let serveur = ServeurScripte::new(Vec::new());
    let console = Rc::new(RefCell::new(ConsoleScriptee::default()));
    let dyn_console: Rc<RefCell<dyn Console>> = console.clone();
    let mut repris = Jeu::nouveau(
        &serveur,
        &prompt_du_mj,
        dyn_console,
        options(&dossier.chemin().join("donnees"), &campagne),
    )
    .unwrap();
    {
        let s = repris.session();
        let combat = s.combat.as_ref().unwrap();
        assert!(s.a_pied() && combat.round == 3);
        let joueur = s.indice(JOUEUR).unwrap();
        assert_eq!(combat.au_tour_de(), Some(joueur));
        let ganger = s.indice("ganger").unwrap();
        assert_eq!(combat.combattants[ganger].fiche.pnj().unwrap().pv, 4);
    }
    // Il reprend avant tout tour du MJ ; le joueur arrête de nouveau : la sauvegarde garde toujours le combat
    assert!(matches!(repris.jouer(), Err(ErreurJeu::Interrompu(_))));
    assert!(
        console
            .borrow()
            .texte()
            .contains("Le combat reprend là où tu l'avais laissé (round 3).")
    );
    assert!(serveur.recus.borrow().is_empty());
    let sauvee: Value =
        serde_json::from_str(&std::fs::read_to_string(campagne.join("sauvegarde.json")).unwrap()).unwrap();
    assert_eq!(sauvee["combat"]["round"], 3);
}

#[test]
fn la_sauvegarde_garde_le_combat_et_la_fiche_du_debut_du_tour() {
    let dossier = DossierTemporaire::new();
    let campagne = dossier.chemin().join("campagne");
    let serveur = ServeurScripte::new(Vec::new());
    let console = Rc::new(RefCell::new(ConsoleScriptee::default()));
    let mut jeu = jeu_dans(combat_a_pied(&[]), &serveur, &console, &campagne);
    let pv = jeu.session().personnage.borrow().pv;
    assert!(jeu.combattre_a_pied().is_err());
    // une blessure arrivée après la photo (pendant la défense, par exemple) n'est pas gardée : le tour se rejoue
    jeu.session().personnage.borrow_mut().pv = pv - 3;
    jeu.sauvegarder().unwrap();
    let relue = sauvegarde::charger(&campagne.join("sauvegarde.json")).unwrap();
    assert_eq!(relue.personnage.pv, pv);
    assert!(relue.combat.is_some());
}

#[test]
fn sans_combat_la_sauvegarde_n_a_pas_de_cle_combat() {
    let dossier = DossierTemporaire::new();
    let campagne = dossier.chemin().join("campagne");
    let serveur = victoire();
    let console = Rc::new(RefCell::new(ConsoleScriptee::default()));
    console.borrow_mut().choix.extend([0, 0]); // Attaquer, le ganger
    let mut jeu = jeu_dans(combat_a_pied(&[1]), &serveur, &console, &campagne);
    jeu.combattre_a_pied().unwrap();
    assert!(jeu.session().combat.is_none() && jeu.session().photo_du_combat.is_none());
    jeu.sauvegarder().unwrap();
    let sauvee: Value =
        serde_json::from_str(&std::fs::read_to_string(campagne.join("sauvegarde.json")).unwrap()).unwrap();
    assert!(sauvee.get("combat").is_none());
}

// --- La réflexion coupée, notée au journal (#108) -------------------------------------------------------------------

#[test]
fn une_narration_redemandee_se_note_au_journal() {
    let dossier = DossierTemporaire::new();
    let serveur = ServeurScripte::new(vec![
        Replique::ApresCoupure("Je cherche l'atelier dans ma mémoire.".into()),
        texte("La ruelle est vide."),
        texte("Rien ne bouge."),
    ]);
    let console = Rc::new(RefCell::new(ConsoleScriptee::default()));
    let mut jeu = jeu_dans(session_kaito(&[]), &serveur, &console, dossier.chemin());
    jeu.raconter(&mut |t| t.tour("J'entre dans l'atelier."), "", true)
        .unwrap();
    assert_eq!(
        console.borrow().notes,
        [(
            "mj".to_string(),
            "Réflexion du MJ coupée par son budget : narration redemandée sans réflexion.".to_string()
        )]
    );
    assert!(console.borrow().texte().contains("La ruelle est vide."));
    // Un tour sans coupure ne note rien de plus : le compteur repart de zéro
    jeu.raconter(&mut |t| t.tour("J'attends."), "", true).unwrap();
    assert_eq!(console.borrow().notes.len(), 1);
    assert_eq!(jeu.table.reflexions_coupees, 0);
}

#[test]
fn le_bilan_dit_combien_de_narrations_ont_ete_redemandees() {
    assert_eq!(
        crate::table::bilan_des_coupures(3),
        "Réflexion du MJ coupée par son budget : narration redemandée sans réflexion (3 fois)."
    );
}
