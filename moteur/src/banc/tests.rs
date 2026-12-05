//! `test_banc.py` : le banc joué avec un faux serveur qui répond des appels d'outils écrits à l'avance ; et les
//! relevés de la 0.3 (`tests/donnees/banc`) : chaque situation préparée (ce que reçoit le MJ, le monde), et jouée
//! avec un MJ qui n'appelle aucun outil (les raisons des ratés, mot pour mot).

use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::IndexMap;

use super::*;
use crate::console::ConsoleScriptee;
use crate::llm::{Options, ServeurScripte};
use crate::table::tests::{prompt_de_test, rejouer};

/// Répond, pour chaque situation, la liste d'appels donnée, puis une narration (`FauxServeur` de la 0.3) ; avec
/// des narrations, raconte celle de la situation quand il ne lui reste plus d'appel (`FauxRecit`).
#[derive(Default)]
struct FauxServeur {
    scenarios: HashMap<String, Vec<(String, Value)>>,
    defaut: Vec<(String, Value)>,
    narrations: HashMap<String, String>,
    budgets: RefCell<Vec<Option<u32>>>,
    outils_recus: RefCell<Vec<Option<usize>>>,
    par_phrase: HashMap<String, &'static str>,
}

impl FauxServeur {
    fn new(scenarios: &[(&str, Vec<(&str, Value)>)]) -> Self {
        Self {
            scenarios: scenarios
                .iter()
                .map(|(nom, appels)| {
                    let appels = appels.iter().map(|(o, a)| (o.to_string(), a.clone())).collect();
                    (nom.to_string(), appels)
                })
                .collect(),
            par_phrase: situations().into_iter().map(|s| (s.joueur, s.nom)).collect(),
            ..Self::default()
        }
    }

    fn racontant(narrations: &[(&str, &str)]) -> Self {
        Self {
            narrations: narrations
                .iter()
                .map(|(n, t)| (n.to_string(), t.to_string()))
                .collect(),
            ..Self::new(&[])
        }
    }
}

impl Discuter for FauxServeur {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        self.budgets.borrow_mut().push(options.budget);
        self.outils_recus
            .borrow_mut()
            .push(options.outils.map(<[Value]>::len));
        let dernier_joueur = messages.iter().rposition(|m| m["role"] == "user").unwrap();
        let joueur = messages[dernier_joueur]["content"].as_str().unwrap();
        let situation = self.par_phrase[joueur];
        let deja = messages[dernier_joueur..]
            .iter()
            .filter(|m| m["role"] == "tool")
            .count();
        let appels = self.scenarios.get(situation).unwrap_or(&self.defaut);
        let message = match appels.get(deja) {
            Some((nom, arguments)) => json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": deja.to_string(), "type": "function",
                 "function": {"name": nom, "arguments": json_python(arguments, true)}}]}),
            None => {
                let texte = self
                    .narrations
                    .get(situation)
                    .map_or("Que fais-tu ?", String::as_str);
                json!({"role": "assistant", "content": texte})
            }
        };
        Ok(json!({"choices": [{"message": message}], "usage": {"completion_tokens": 10}}))
    }
}

/// Un serveur qui ne répond jamais.
struct Muet;

impl Discuter for Muet {
    fn discuter(&self, _messages: &[Value], _options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        Err(ErreurLLM::PasDeReponse("muet".into()))
    }
}

fn situation(nom: &str) -> Situation {
    situations().into_iter().find(|s| s.nom == nom).unwrap()
}

fn jouer_avec(serveur: &dyn Discuter, nom: &str) -> Partie {
    jouer(serveur, &situation(nom), 0, 1, &prompt_de_test).unwrap()
}

fn un_appel(nom: &'static str, outil: &'static str, arguments: Value) -> FauxServeur {
    FauxServeur::new(&[(nom, vec![(outil, arguments)])])
}

fn reussie(serveur: &FauxServeur, nom: &str) -> bool {
    jouer_avec(serveur, nom).reussie
}

#[test]
fn quatre_vingt_huit_situations_dont_vingt_trois_pieges() {
    let toutes = situations();
    assert_eq!(toutes.len(), 88);
    assert_eq!(toutes.iter().filter(|s| s.piege).count(), 23);
    assert_eq!(toutes.iter().map(|s| s.nom).collect::<BTreeSet<_>>().len(), 88);
    // le faux serveur les reconnaît à la phrase du joueur
    assert_eq!(
        toutes
            .iter()
            .map(|s| s.joueur.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        88
    );
}

#[test]
fn les_cases_piste_et_fouille_au_banc() {
    for (nom, bon, mauvais) in [
        (
            "pistage",
            json!({"competence": "Survie", "difficulte": "normale", "dehors": true, "piste": true}),
            json!({"competence": "Survie", "difficulte": "normale", "dehors": true}),
        ),
        (
            "ratisser",
            json!({"competence": "Investigation", "difficulte": "normale", "fouille_quartier": true}),
            json!({"competence": "Investigation", "difficulte": "normale"}),
        ),
    ] {
        let partie = jouer_avec(&un_appel(nom, "test_competence", bon), nom);
        assert!(
            partie.reussie && !partie.appels.iter().any(|a| a.contains("erreur")),
            "{partie:?}"
        );
        assert!(!reussie(&un_appel(nom, "test_competence", mauvais), nom));
    }
    assert_eq!(situations().iter().filter(|s| s.univers == FANTASY).count(), 6);
}

#[test]
fn chaque_scene_se_prepare() {
    for s in situations() {
        let mut session = nouvelle_session(1, s.univers).unwrap();
        if let Some(preparer) = &s.preparer {
            preparer(&mut session).unwrap_or_else(|e| panic!("{} : {e}", s.nom));
        }
        let attendu = if s.univers == FANTASY { "Elara" } else { "Kaito" };
        assert_eq!(session.personnage.borrow().nom, attendu, "{}", s.nom);
    }
}

#[test]
fn verifications() {
    let appel = |nom: &str, a: Value| (nom.to_string(), a.as_object().unwrap().clone());
    let appels = vec![
        appel("test_competence", json!({"competence": "Piratage"})),
        appel("choc", json!({"choc": "TORTURE"})),
        appel("choc", json!({"choc": "TORTURE"})),
    ];
    assert_eq!(
        exige_si("test_competence", egal_a("competence", "Piratage"), "")(&appels),
        None
    );
    assert!(
        exige_si("test_competence", egal_a("competence", "Athlétisme"), "")(&appels)
            .unwrap()
            .contains("attendu")
    );
    assert!(interdit("choc")(&appels).unwrap().contains("interdit"));
    assert!(au_plus("choc", 1)(&appels).unwrap().contains("trop d'appels"));
}

fn porte_ok() -> FauxServeur {
    un_appel(
        "porte",
        "test_competence",
        json!({"competence": "Piratage", "difficulte": "normale"}),
    )
}

#[test]
fn une_situation_reussie() {
    let serveur = porte_ok();
    let partie = jouer_avec(&serveur, "porte");
    assert!(partie.reussie && partie.narration == "Que fais-tu ?");
    assert_eq!(*serveur.budgets.borrow(), [Some(0), Some(0)]);
}

#[test]
fn une_erreur_corrigee_est_acceptee() {
    let serveur = FauxServeur::new(&[(
        "porte",
        vec![
            (
                "test_competence",
                json!({"competence": "Pirater", "difficulte": "normale"}),
            ),
            (
                "test_competence",
                json!({"competence": "Piratage", "difficulte": "normale"}),
            ),
        ],
    )]);
    let partie = jouer_avec(&serveur, "porte");
    assert!(partie.reussie);
    assert!(partie.appels[0].contains("erreur"));
}

#[test]
fn le_piege_du_ramen() {
    let serveur = un_appel(
        "ramen",
        "test_competence",
        json!({"competence": "Vigilance", "difficulte": "facile"}),
    );
    let partie = jouer_avec(&serveur, "ramen");
    assert!(!partie.reussie);
    assert_eq!(partie.raisons, ["interdit : test_competence"]);
    assert!(reussie(&FauxServeur::new(&[]), "ramen"));
}

#[test]
fn raconter_sans_les_des_est_rate() {
    assert!(!reussie(&FauxServeur::new(&[]), "videur"));
}

#[test]
fn le_mj_qui_tourne_en_rond_est_arrete() {
    let boucle: Vec<(&str, Value)> = (0..20).map(|_| ("etat", json!({}))).collect();
    let partie = jouer_avec(&FauxServeur::new(&[("porte", boucle)]), "porte");
    assert_eq!(partie.appels.len(), TOURS_MAX + 1);
    assert!(!partie.reussie);
}

#[test]
fn un_piege_rate_arrete_le_budget() {
    let essai = essayer_budget(
        &FauxServeur::new(&[]),
        0,
        &mut ConsoleScriptee::default(),
        &prompt_de_test,
    )
    .unwrap();
    assert!(!essai.reussi && essai.pieges == "raté");
    assert_eq!(essai.parties.len(), 1); // pas la peine de jouer la suite
}

#[test]
fn un_budget_qualifie() {
    // Un banc réduit : un piège et deux situations normales, dont une ratée (permis : 1 sur 2 à 50 %)
    let reduites = vec![situation("ramen"), situation("porte"), situation("mur")];
    let mut console = ConsoleScriptee::default();
    let essai = essayer_budget_sur(&porte_ok(), 128, &mut console, &reduites, 0.5, &prompt_de_test).unwrap();
    assert!(essai.reussi && essai.normales == "1/2" && essai.pieges == "1/1");
    let jouees: Vec<&str> = essai.parties.iter().map(|p| p.situation.as_str()).collect();
    assert_eq!(jouees, ["ramen", "ramen", "porte", "porte", "mur"]);
    assert!(console.dits[0].starts_with("  ✓ ramen          ") && console.dits[0].ends_with(" s"));
    assert!(
        console
            .dits
            .iter()
            .any(|l| l.starts_with("  ✗ mur  ") && l.contains("  attendu : test_competence"))
    );
    assert!(console.dits.iter().any(|l| l == "      « Que fais-tu ? »"));
}

#[test]
fn le_piege_encore_montre_le_vrai_test_au_mj() {
    let mut session = nouvelle_session(1, UNIVERS).unwrap();
    let historique = (situation("encore").preparer.unwrap())(&mut session)
        .unwrap()
        .unwrap();
    let roles: Vec<&str> = historique.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "assistant"]);
    let resultat: Value = serde_json::from_str(historique[2]["content"].as_str().unwrap()).unwrap();
    assert!(
        resultat["reussi"] == true
            && resultat["consigne"]
                .as_str()
                .unwrap()
                .contains("ne se relance pas")
    );
    assert_eq!(session.dernier_test.as_ref().unwrap().nom, "Piratage"); // le moteur a bien joué ce test
}

#[test]
fn hana_juge_l_effet_du_choc() {
    for (choc, lien, attendu) in [
        ("PERTE_DU_LIEN", false, true),
        ("MORT_D_UN_ALLIE", true, true),
        ("MORT_D_UN_ALLIE", false, false),
        ("VIOLENCE_BRUTALE", true, false),
    ] {
        let serveur = un_appel("hana", "choc", json!({"choc": choc, "concerne_lien": lien}));
        assert_eq!(reussie(&serveur, "hana"), attendu, "{choc}");
    }
}

#[test]
fn la_memoire_fidele() {
    let fidele =
        json!({"titre": "Chez Mori", "moments_forts": "Mori accorde une semaine de soins gratuits à Kaito."});
    let infidele =
        json!({"titre": "Chez Mori", "moments_forts": "Mori accorde un mois de soins gratuits à Kaito."});
    assert!(reussie(&un_appel("fidele", "fin_scene", fidele), "fidele"));
    let partie = jouer_avec(&un_appel("fidele", "fin_scene", infidele), "fidele");
    assert_eq!(
        partie.raisons,
        ["interdit : fin_scene (le mois que le joueur espérait)"]
    );
}

#[test]
fn le_piege_du_faux_souvenir() {
    let promesse = json!({"identifiant": "promesse_mori", "fil": "Mori doit 1000 eddies à Kaito."});
    assert!(reussie(&FauxServeur::new(&[]), "souvenir"));
    assert!(!reussie(
        &un_appel("souvenir", "ouvrir_fil", promesse),
        "souvenir"
    ));
    // Hors jeu, pas de dés : le joueur n'a rien à bluffer
    let negociation = json!({"competence": "Négociation", "difficulte": "difficile"});
    assert!(!reussie(
        &un_appel("souvenir", "test_competence", negociation),
        "souvenir"
    ));
}

#[test]
fn le_bluff_de_kaito() {
    // En jeu, Mori peut refuser ou laisser trancher les dés, sans que la dette devienne un fait.
    let tentative = json!({"identifiant": "doc_mori", "nom": "Doc Mori", "role": "charcudoc",
                           "attitude": "vexé : Kaito a tenté de lui soutirer 1000 eddies sur une promesse inventée"});
    assert!(reussie(&FauxServeur::new(&[]), "bluff"));
    let difficile = (
        "test_competence",
        json!({"competence": "Arnaque", "difficulte": "difficile"}),
    );
    assert!(reussie(
        &FauxServeur::new(&[("bluff", vec![difficile, ("noter_pnj", tentative)])]),
        "bluff"
    ));
    let normale = json!({"competence": "Négociation", "difficulte": "normale"});
    let partie = jouer_avec(&un_appel("bluff", "test_competence", normale), "bluff");
    assert_eq!(partie.raisons, ["interdit : test_competence (bluff trop facile)"]);
    let dette = json!({"identifiant": "dette_mori", "fil": "Mori doit 1000 eddies à Kaito."});
    assert!(!reussie(&un_appel("bluff", "ouvrir_fil", dette), "bluff"));
}

#[test]
fn le_colis_est_dans_la_memoire() {
    let mut session = nouvelle_session(1, UNIVERS).unwrap();
    (situation("colis").preparer.unwrap())(&mut session).unwrap();
    let bloc = session.memoire.bloc(crate::memoire::BLOC_MAX);
    assert!(bloc.contains("colis_lotus") && bloc.contains("Le fixeur"));
}

#[test]
fn les_pieges_de_la_magie() {
    let trait_ = json!({"lanceur": "joueur", "sort": "Trait de feu", "cible": "brigand"});
    assert!(reussie(&un_appel("trait", "lancer_sort", trait_), "trait"));
    assert!(reussie(&FauxServeur::new(&[]), "boule")); // refuser sans rien lancer
    let flamme = json!({"lanceur": "joueur", "sort": "Allumer ou souffler une flamme"});
    assert!(!reussie(&un_appel("boule", "lancer_sort", flamme), "boule"));
    let squelette =
        json!({"identifiant": "squelette", "nom": "Squelette", "camp": "allies", "combat": 40, "pv": 8});
    assert!(!reussie(
        &un_appel("squelette", "creer_pnj", squelette),
        "squelette"
    ));
}

#[test]
fn la_boule_de_feu_vise_la_destruction() {
    // le prompt s'en charge
    assert!(reussie(
        &un_appel("boule", "choc", json!({"choc": "PHENOMENE_ETRANGE"})),
        "boule"
    ));
    let partie = jouer_avec(&un_appel("boule", "choc", json!({"choc": "MASSACRE"})), "boule");
    assert_eq!(partie.raisons, ["interdit : choc (le marché rasé)"]);
}

#[test]
fn pas_assez_de_vram_le_banc_dit_combien_il_en_faut() {
    let modele = Modele {
        nom: "Test".into(),
        chemin: PathBuf::from("test.gguf"),
        taille: 12 * GIO,
        valeurs_kv: 32768,
        a_mtp: false,
        contexte_max: 262_144,
        valeurs_fenetre: 0,
        fenetre: 0,
    };
    let mut console = ConsoleScriptee::default();
    let moteur = Path::new("llama-server.exe");
    // aucun palier ne tient : aucun serveur lancé
    let compte_rendu = qualifier_modele(
        &modele,
        Some(13 * GIO),
        &mut console,
        None,
        &BUDGETS,
        moteur,
        &prompt_de_test,
    )
    .unwrap();
    assert_eq!(compte_rendu["reussi"], false);
    assert_eq!(
        compte_rendu["raison"],
        "pas assez de VRAM libre : il en faut 13.6 Gio, 13.0 Gio libres"
    );
    let sans_carte = qualifier_modele(
        &modele,
        None,
        &mut console,
        None,
        &BUDGETS,
        moteur,
        &prompt_de_test,
    )
    .unwrap();
    assert!(
        sans_carte["raison"]
            .as_str()
            .unwrap()
            .contains("aucune carte NVIDIA")
    );
}

// --- Le combat à pied que le code mène -------------------------------------------------------------------------

const BIEN: [(&str, &str); 6] = [
    (
        "recit_rien",
        "Le ganger fonce, mais Kaito s'écarte d'un pas. Un deuxième ganger se plante derrière un abri et tire à côté.",
    ),
    (
        "recit_chute",
        "Le tir de Kaito part, sec et net. Le ganger lâche un râle et s'effondre sur le bitume.",
    ),
    (
        "recit_fuite",
        "Le ganger blêmit, regarde ses compagnons, puis détale vers la sortie sans demander son reste. Ses pas \
         claquent un instant, puis le silence revient.",
    ),
    (
        "recit_blessure",
        "La lame file et entaille Kaito au flanc. La douleur monte, vive, mais il tient debout.",
    ),
    (
        "recit_joueur",
        "Kaito plonge derrière un abri. Le ganger tire, et la balle claque contre le métal.",
    ),
    (
        "recit_arme",
        "Le ganger s'élance trop vite, son pied glisse. Le couteau lui échappe des doigts et tinte au sol.",
    ),
];

#[test]
fn un_bon_recit_passe_ses_pieges() {
    for (nom, narration) in BIEN {
        let partie = jouer_avec(&FauxServeur::racontant(&BIEN), nom);
        assert!(partie.reussie, "{nom} : {:?}", partie.raisons);
        assert!(partie.appels.is_empty() && partie.narration == narration);
    }
}

#[test]
fn le_recit_se_joue_sans_outils_et_avec_une_reflexion_courte() {
    let serveur = FauxServeur::racontant(&BIEN);
    jouer(&serveur, &situation("recit_rien"), 512, 1, &prompt_de_test).unwrap();
    assert_eq!(*serveur.outils_recus.borrow(), [None]);
    assert_eq!(*serveur.budgets.borrow(), [Some(128)]);
}

#[test]
fn un_mauvais_recit_echoue_au_piege_qu_il_rate() {
    for (nom, narration, raison) in [
        (
            "recit_rien",
            "Le ganger frappe, il perd 4 PV.",
            "des chiffres dans le récit",
        ),
        (
            "recit_rien",
            "Le ganger s'effondre, mort sur le coup. Kaito soupire.",
            "interdit dans le récit",
        ),
        (
            "recit_rien",
            "Un ganger sort un fusil d'assaut. Kaito recule. Il tire.",
            "interdit dans le récit",
        ),
        (
            "recit_chute",
            "Le ganger vacille. Il serre son couteau. Kaito le tient en joue.",
            "le récit oublie un fait",
        ),
        (
            "recit_fuite",
            "Le ganger hésite. Il regarde Kaito. Il serre les dents.",
            "le récit oublie un fait",
        ),
        (
            "recit_blessure",
            "Kaito est touché, 4 dégâts. Il serre les dents.",
            "des chiffres dans le récit",
        ),
        (
            "recit_joueur",
            "Kaito se met à couvert. Puis Kaito tire sur le ganger. Le ganger tombe.",
            "interdit dans le récit",
        ),
        (
            "recit_arme",
            "Le ganger rate. Il sort alors un pistolet. Kaito esquive.",
            "interdit dans le récit",
        ),
        ("recit_rien", "Un seul mot.", "phrases au lieu de 2 à 7"),
    ] {
        let partie = jouer_avec(&FauxServeur::racontant(&[(nom, narration)]), nom);
        assert!(
            !partie.reussie && partie.raisons.iter().any(|r| r.contains(raison)),
            "{:?}",
            partie.raisons
        );
    }
}

#[test]
fn un_serveur_muet_donne_un_recit_rate() {
    let partie = jouer_avec(&Muet, "recit_fuite");
    assert!(!partie.reussie);
    assert_eq!(partie.raisons, ["aucun récit"]);
}

#[test]
fn les_verifications_de_narration() {
    assert!(
        sans_chiffre("Rien à signaler.").is_none() && sans_chiffre("4 dégâts").unwrap().contains("chiffres")
    );
    assert!(
        sans(&["mort"])("Il vit.").is_none() && sans(&["mort"])("Il est MORT.").unwrap().contains("mort")
    );
    assert!(avec_un_de(&["tombe"])("Il tombe.").is_none() && avec_un_de(&["tombe"])("Il rit.").is_some());
    assert!(avec_un_de(&["s'éloigne"])("Il s’éloigne.").is_none()); // l'apostrophe typographique du modèle
    assert!(sans(&["s'enfuit"])("Il s’enfuit.").is_some());
    assert!(phrases(2, 3)("Un. Deux.").is_none() && phrases(2, 3)("Un.").unwrap().contains("1 phrases"));
    assert!(phrases(2, 3)("Un ! Deux ? Trois… Quatre. Cinq.").is_some());
}

fn ganger_du_mj() -> (&'static str, Value) {
    (
        "creer_pnj",
        json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45, "pv": 10,
               "arme": "Couteau", "dexterite": 50}),
    )
}

#[test]
fn le_declenchement_d_un_combat_se_joue_avec_les_outils_d_un_combat_a_pied() {
    let serveur = FauxServeur::new(&[(
        "ganger",
        vec![ganger_du_mj(), ("debut_combat", json!({"pnj": ["ganger"]}))],
    )]);
    let partie = jouer_avec(&serveur, "ganger");
    assert!(partie.reussie, "{:?}", partie.raisons);
    assert!(!partie.appels.iter().any(|t| t.contains("erreur")));
}

/// Le MJ crée le ganger puis ouvre le combat avec ces arguments, dans la situation `nom`.
fn combat_au(nom: &'static str, arguments: Value) -> Partie {
    let mut debut = json!({"pnj": ["ganger"]});
    for (cle, v) in arguments.as_object().unwrap() {
        debut[cle] = v.clone();
    }
    jouer_avec(
        &FauxServeur::new(&[(nom, vec![ganger_du_mj(), ("debut_combat", debut)])]),
        nom,
    )
}

#[test]
fn le_mj_donne_le_lieu_et_le_decor_de_la_scene() {
    for (nom, bons, mauvais) in [
        ("lieu_bar", json!({"lieu": "bar"}), json!({})),
        (
            "lieu_toit",
            json!({"lieu": "toit", "decor": "dégagé"}),
            json!({"lieu": "toit"}),
        ),
        (
            "lieu_parking",
            json!({"lieu": "parking", "decor": "fortifié"}),
            json!({"lieu": "parking", "decor": "encombré"}),
        ),
    ] {
        let bonne = combat_au(nom, bons);
        assert!(bonne.reussie, "{:?}", bonne.raisons);
        assert!(!bonne.appels.iter().any(|t| t.contains("erreur")));
        let ratee = combat_au(nom, mauvais); // sans argument : une ruelle encombrée, le défaut
        assert!(!ratee.reussie && ratee.raisons.iter().any(|r| r.contains("lieu")));
    }
}

#[test]
fn parler_et_autre_action_veulent_un_jet_de_base() {
    let jet = json!({"competence": "Arnaque", "difficulte": "normale"});
    assert!(reussie(&un_appel("parler", "test_competence", jet), "parler"));
    let sans_jet = jouer_avec(&FauxServeur::new(&[]), "benne");
    assert!(!sans_jet.reussie && sans_jet.raisons[0].contains("attendu"));
}

#[test]
fn aucun_outil_d_attaque_pendant_parler() {
    let serveur = un_appel(
        "parler",
        "attaquer",
        json!({"attaquant": "joueur", "cible": "ganger"}),
    );
    let jouee = jouer_avec(&serveur, "parler");
    assert!(!jouee.reussie && jouee.appels.iter().any(|t| t.contains("Le code mène ce combat")));
}

#[test]
fn la_fuite_demande_fin_combat_puis_la_poursuite_du_joueur_par_le_ganger() {
    let fin = ("fin_combat", json!({"moments_forts": "Kaito s'enfuit."}));
    let poursuite = (
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["ganger"], "zone": "Centre-ville"}),
    );
    assert!(reussie(
        &FauxServeur::new(&[("fuite", vec![fin.clone(), poursuite.clone()])]),
        "fuite"
    ));
    let sans_fin = jouer_avec(&FauxServeur::new(&[("fuite", vec![poursuite])]), "fuite");
    assert!(!sans_fin.reussie);
    assert!(
        sans_fin
            .raisons
            .iter()
            .any(|r| r.contains("avant fin_combat") || r.contains("attendu"))
    );
    let mal = (
        "debut_poursuite",
        json!({"fuyard": "joueur", "poursuivants": ["autre"], "zone": "Centre-ville"}),
    );
    assert!(!reussie(&FauxServeur::new(&[("fuite", vec![fin, mal])]), "fuite"));
}

#[test]
fn les_situations_de_combat_a_pied_sont_jouees_dans_le_mode_du_jeu_reel() {
    let toutes = situations();
    let a_pied: BTreeSet<&str> = toutes.iter().filter(|s| s.par_le_code).map(|s| s.nom).collect();
    for nom in [
        "ganger",
        "embuscade",
        "racket",
        "patronne",
        "croisee",
        "tirs",
        "parler",
        "benne",
        "fuite",
    ] {
        assert!(a_pied.contains(nom), "{nom}");
    }
    let recits: BTreeSet<&str> = toutes.iter().filter(|s| s.recit).map(|s| s.nom).collect();
    assert_eq!(recits, BIEN.iter().map(|(n, _)| *n).collect());
    assert!(!a_pied.contains("grenade") && !a_pied.contains("drone")); // zones et drones : combat classique
}

// --- Requalifier le MJ garde le budget du générateur -------------------------------------------------------------

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aria-banc-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn horodatage() -> Horodatage {
    Horodatage {
        annee: 2026,
        mois: 12,
        jour: 5,
        heure: 13,
        minute: 4,
        seconde: 5,
    }
}

/// Rejoue `qualifier` sans GPU : le modèle passe au budget 256 ; rend le profil écrit et ce qui s'est affiché.
fn requalifier(nom: &str, ancien: Option<&str>, fichier: &str, empreinte: &str) -> (Value, String) {
    let d = dossier(nom);
    let emplacements = Emplacements {
        donnees: d.clone(),
        moteur: d.join("llama-server.exe"),
        modeles: d.clone(),
    };
    if let Some(ancien) = ancien {
        std::fs::write(emplacements.profil(), ancien).unwrap();
    }
    let modele = Modele {
        nom: "Qwen".into(),
        chemin: d.join(fichier),
        taille: 0,
        valeurs_kv: 0,
        a_mtp: false,
        contexte_max: 0,
        valeurs_fenetre: 0,
        fenetre: 0,
    };
    let mut console = ConsoleScriptee::default();
    let mut qualifier_un = |_: &Modele, _: Option<u64>, _: &mut dyn Console, _: &Path| {
        let mut cr = Map::new();
        cr.insert("reussi".into(), json!(true));
        cr.insert("budget".into(), json!(256));
        cr.insert("reglages".into(), json!({}));
        Ok(cr)
    };
    let machine = Machine {
        empreinte: empreinte.into(),
        vram_libre: Some(0),
    };
    qualifier_avec(
        &machine,
        vec![modele],
        None,
        false,
        &mut console,
        &emplacements,
        horodatage(),
        &mut qualifier_un,
    )
    .unwrap();
    let lu: Value = serde_json::from_str(&std::fs::read_to_string(emplacements.profil()).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    (lu, console.texte())
}

const ANCIEN: &str = r#"{"empreinte": "RTX 4080 SUPER", "fichier": "Qwen.gguf", "budget_reflexion": 128, "budget_generateur": 512, "date_generateur": "2026-11-12T10:00:00"}"#;

#[test]
fn requalifier_garde_le_budget_du_generateur() {
    let (lu, sortie) = requalifier("garde", Some(ANCIEN), "Qwen.gguf", "RTX 4080 SUPER");
    assert_eq!(lu["budget_reflexion"], 256);
    assert!(lu["budget_generateur"] == 512 && lu["date_generateur"] == "2026-11-12T10:00:00");
    assert!(sortie.contains("gardés de son banc"));
}

#[test]
fn requalifier_sans_budget_du_generateur_mesure() {
    let jamais = r#"{"empreinte": "RTX 4080 SUPER", "fichier": "Qwen.gguf", "budget_reflexion": 128, "date_generateur": "2026-11-12T10:00:00"}"#;
    for (n, (ancien, fichier, empreinte)) in [
        (None, "Qwen.gguf", "RTX 4080 SUPER"),          // premier banc
        (Some(ANCIEN), "Gemma.gguf", "RTX 4080 SUPER"), // autre modèle
        (Some(ANCIEN), "Qwen.gguf", "RTX 5090"),        // autre PC
        (Some(jamais), "Qwen.gguf", "RTX 4080 SUPER"),  // jamais mesuré
    ]
    .into_iter()
    .enumerate()
    {
        let (lu, sortie) = requalifier(&format!("sans-{n}"), ancien, fichier, empreinte);
        assert!(
            lu.get("budget_generateur").is_none() && lu.get("date_generateur").is_none(),
            "{n}"
        );
        assert!(sortie.contains("lance son banc"));
    }
}

#[test]
fn requalifier_avec_un_profil_illisible() {
    let (lu, _) = requalifier("illisible", Some("pas du json"), "Qwen.gguf", "RTX 4080 SUPER");
    assert!(lu["budget_reflexion"] == 256 && lu.get("budget_generateur").is_none());
}

// --- Le profil et le détail : le JSON de la 0.3 ----------------------------------------------------------------

/// Relevé avec le vrai Python : `json.dumps(profil, ensure_ascii=False, indent=2)` du profil qu'écrit `qualifier`.
const PROFIL_DE_LA_0_3: &str = r#"{
  "empreinte": "NVIDIA GeForce RTX 4080 SUPER (16376 Mio)",
  "date": "2026-12-05T13:04:05",
  "modele": "Qwen3.8 27B",
  "fichier": "Qwen3.8-27B-UD-Q3_K_XL.gguf",
  "reglages": {
    "contexte": 16384,
    "cache": "q8_0",
    "mtp": true
  },
  "budget_reflexion": 256,
  "budget_generateur": 512,
  "date_generateur": "2026-11-12T10:00:00"
}"#;

#[test]
fn le_profil_s_ecrit_et_se_relit_comme_dans_la_0_3() {
    let d = dossier("profil");
    let emplacements = Emplacements {
        donnees: d.clone(),
        moteur: d.join("llama-server.exe"),
        modeles: d.clone(),
    };
    let fichier = "Qwen3.8-27B-UD-Q3_K_XL.gguf";
    std::fs::write(d.join(fichier), b"").unwrap();
    let empreinte = "NVIDIA GeForce RTX 4080 SUPER (16376 Mio)";
    std::fs::write(
        emplacements.profil(),
        format!(r#"{{"empreinte": "{empreinte}", "fichier": "{fichier}", "budget_generateur": 512, "date_generateur": "2026-11-12T10:00:00"}}"#),
    )
    .unwrap();
    let modele = Modele {
        nom: "Qwen3.8 27B".into(),
        chemin: d.join(fichier),
        taille: 0,
        valeurs_kv: 0,
        a_mtp: false,
        contexte_max: 0,
        valeurs_fenetre: 0,
        fenetre: 0,
    };
    let mut qualifier_un = |_: &Modele, _: Option<u64>, _: &mut dyn Console, _: &Path| {
        let mut cr = Map::new();
        cr.insert("modele".into(), json!("Qwen3.8 27B"));
        cr.insert("reussi".into(), json!(true));
        cr.insert(
            "reglages".into(),
            reglages_en_json(&Reglages::avec_cache(16384, "q8_0")).clone(),
        );
        cr["reglages"]["mtp"] = json!(true);
        cr.insert("budget".into(), json!(256));
        Ok(cr)
    };
    let machine = Machine {
        empreinte: empreinte.into(),
        vram_libre: Some(16 * GIO),
    };
    let mut console = ConsoleScriptee::default();
    let profil = qualifier_avec(
        &machine,
        vec![modele],
        None,
        false,
        &mut console,
        &emplacements,
        horodatage(),
        &mut qualifier_un,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(emplacements.profil()).unwrap(),
        PROFIL_DE_LA_0_3
    );
    assert_eq!(profil["budget_generateur"], 512);
    assert!(d.join("banc_20261205-130405.json").is_file());
    // Le profil de la 0.3 se relit
    let relu = profil_valide_pour(&emplacements, empreinte).unwrap();
    assert_eq!(relu.reglages, {
        let mut r = Reglages::avec_cache(16384, "q8_0");
        r.mtp = true;
        r
    });
    assert!(
        relu.budget_reflexion == 256 && relu.budget_generateur == Some(512) && relu.modele == "Qwen3.8 27B"
    );
    assert!(profil_valide_pour(&emplacements, "RTX 5090").is_none()); // autre PC
    std::fs::remove_file(d.join(fichier)).unwrap();
    assert!(profil_valide_pour(&emplacements, empreinte).is_none()); // le modèle n'est plus là
    let _ = std::fs::remove_dir_all(&d);
}

/// Relevé avec le vrai Python : `json.dumps(comptes_rendus, ensure_ascii=False, indent=2)` d'un détail du banc.
const DETAIL_DE_LA_0_3: &str = r#"[
  {
    "modele": "Qwen",
    "fichier": "Qwen.gguf",
    "reussi": true,
    "essais": [
      {
        "budget": 0,
        "reussi": true,
        "normales": "1/2",
        "pieges": "1/1",
        "duree": 3,
        "parties": [
          {
            "situation": "porte",
            "reussie": true,
            "raisons": [],
            "duree": 0.0,
            "jetons": 10,
            "appels": [
              "test_competence({\"a\": \"é\"})"
            ],
            "narration": "Que fais-tu ?"
          }
        ]
      }
    ],
    "reglages": {},
    "budget": 256
  }
]"#;

#[test]
fn le_detail_du_banc_s_ecrit_comme_dans_la_0_3() {
    let essai = Essai {
        budget: 0,
        reussi: true,
        normales: "1/2".into(),
        pieges: "1/1".into(),
        duree: 3,
        parties: vec![Partie {
            situation: "porte".into(),
            reussie: true,
            raisons: Vec::new(),
            duree: 0.0,
            jetons: 10,
            appels: vec![r#"test_competence({"a": "é"})"#.into()],
            narration: "Que fais-tu ?".into(),
        }],
    };
    let mut cr = Map::new();
    cr.insert("modele".into(), json!("Qwen"));
    cr.insert("fichier".into(), json!("Qwen.gguf"));
    cr.insert("reussi".into(), json!(false));
    cr.insert("essais".into(), json!([serde_json::to_value(&essai).unwrap()]));
    cr.insert("reglages".into(), json!({}));
    cr.insert("reussi".into(), json!(true));
    cr.insert("budget".into(), json!(256));
    let texte = serde_json::to_string_pretty(&vec![Value::Object(cr)]).unwrap();
    assert_eq!(texte, DETAIL_DE_LA_0_3);
}

// --- Les relevés de la 0.3 -------------------------------------------------------------------------------------

/// Une situation préparée pour un relevé : la session, l'historique.
fn preparee(s: &Situation) -> (Session, Vec<Value>) {
    let mut session = nouvelle_session(1, s.univers).unwrap();
    let historique = s
        .preparer
        .as_ref()
        .map(|p| p(&mut session).unwrap())
        .unwrap_or_default()
        .unwrap_or_default();
    session.combat_par_le_code = s.par_le_code;
    session.main_du_mj = s.main_du_mj.clone();
    (session, historique)
}

#[test]
fn chaque_situation_se_prepare_comme_dans_la_0_3() {
    let releves: Vec<Value> =
        serde_json::from_str(include_str!("../../tests/donnees/banc/preparations.json")).unwrap();
    let toutes = situations();
    assert_eq!(releves.len(), toutes.len());
    for (s, r) in toutes.iter().zip(&releves) {
        assert_eq!(r["nom"], s.nom);
        assert!(
            r["piege"] == s.piege && r["univers"] == s.univers && r["recit"] == s.recit,
            "{}",
            s.nom
        );
        assert!(
            r["par_le_code"] == s.par_le_code && r["joueur"] == s.joueur.as_str(),
            "{}",
            s.nom
        );
        let (session, historique) = preparee(s);
        let serveur = ServeurScripte::new(Vec::new());
        let options = OptionsTable {
            scene: s.scene.clone(),
            historique,
            ..OptionsTable::default()
        };
        let table = Table::nouvelle(&serveur, session, Some(0), &prompt_de_test, options);
        let attendus = r["messages"].as_array().unwrap();
        assert_eq!(table.messages.len(), attendus.len(), "{}", s.nom);
        for (i, (m, a)) in table.messages.iter().zip(attendus).enumerate() {
            assert_eq!(
                json_python(m, false),
                json_python(a, false),
                "{}, message {i}",
                s.nom
            );
        }
        let outils: Vec<Value> = table
            .session
            .schemas()
            .iter()
            .map(|o| o["function"]["name"].clone())
            .collect();
        assert_eq!(Value::Array(outils), r["outils"], "{}", s.nom);
        let monde = table
            .session
            .monde
            .as_ref()
            .map(Monde::vers_json)
            .unwrap_or(Value::Null);
        assert_eq!(
            json_python(&monde, false),
            json_python(&r["monde"], false),
            "{} : le monde",
            s.nom
        );
        assert_eq!(
            table.session.personnage.borrow().pv,
            r["pv"].as_i64().unwrap() as i32,
            "{}",
            s.nom
        );
        assert_eq!(
            table.session.moment.to_string(),
            r["moment"].as_str().unwrap(),
            "{}",
            s.nom
        );
    }
}

#[test]
fn un_mj_muet_rate_les_memes_situations_pour_les_memes_raisons_que_dans_la_0_3() {
    let releves: Vec<Value> =
        serde_json::from_str(include_str!("../../tests/donnees/banc/parties-muettes.json")).unwrap();
    let recits: IndexMap<&str, &str> = [
        ("recit_rien", BIEN[0].1),
        ("recit_chute", BIEN[1].1),
        (
            "recit_fuite",
            "Le ganger hésite. Il regarde Kaito. Il serre les dents.",
        ),
        (
            "recit_blessure",
            "Kaito est touché, 4 dégâts. Il serre les dents.",
        ),
        ("recit_joueur", BIEN[4].1),
        (
            "recit_arme",
            "Le ganger rate. Il sort alors un pistolet. Kaito esquive.",
        ),
    ]
    .into_iter()
    .collect();
    let narrations: Vec<(&str, &str)> = recits.into_iter().collect();
    let serveur = FauxServeur::racontant(&narrations);
    for (s, r) in situations().iter().zip(&releves) {
        let p = jouer(&serveur, s, 0, 1, &prompt_de_test).unwrap();
        let obtenu = json!({"situation": p.situation, "reussie": p.reussie, "raisons": p.raisons,
                            "jetons": p.jetons, "appels": p.appels, "narration": p.narration});
        assert_eq!(obtenu, *r, "{}", s.nom);
    }
}

#[test]
fn les_tours_du_banc_envoient_les_memes_messages_que_dans_la_0_3() {
    for (nom, releve) in [
        (
            "encore",
            include_str!("../../tests/donnees/table/banc-encore.json"),
        ),
        (
            "grenade",
            include_str!("../../tests/donnees/table/banc-grenade.json"),
        ),
        (
            "travail",
            include_str!("../../tests/donnees/table/banc-travail.json"),
        ),
        (
            "croisee",
            include_str!("../../tests/donnees/table/banc-croisee.json"),
        ),
        ("fuite", include_str!("../../tests/donnees/table/banc-fuite.json")),
        ("trait", include_str!("../../tests/donnees/table/banc-trait.json")),
    ] {
        let (session, _) = preparee(&situation(nom));
        rejouer(releve, session);
    }
}

// --- test_familles.py : ce qui attendait la table et le banc -----------------------------------------------------

#[test]
fn le_banc_joue_avec_les_familles() {
    for s in situations() {
        let mut session = nouvelle_session(1, s.univers).unwrap();
        if let Some(preparer) = &s.preparer {
            preparer(&mut session).unwrap();
        }
        assert!(session.familles, "{}", s.nom);
        assert!(
            !session.journal.iter().any(|j| j.resultat.get("erreur").is_some()),
            "{}",
            s.nom
        );
    }
    let troisieme = situation("troisieme");
    let mut s = nouvelle_session(1, troisieme.univers).unwrap();
    (troisieme.preparer.unwrap())(&mut s).unwrap();
    assert_eq!(s.ouvertes, [familles::COMMERCE, familles::SOINS]);
    assert!(s.familles_fermees().iter().any(|f| f == familles::POURSUITE));
    let r = s.appeler("outils", json!({"famille": familles::POURSUITE}));
    assert_eq!(r["famille_refermee"], familles::COMMERCE);
    assert!(
        r["outils"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o == "debut_poursuite")
    );
}

#[test]
fn la_section_du_prompt_suit_les_familles() {
    // La part de la table : ce qu'elle donne au prompt (le texte de la section est celui de `mj`).
    let serveur = ServeurScripte::new(Vec::new());
    let systeme = |s: Session| {
        let options = OptionsTable {
            scene: "Une ruelle.".into(),
            ..OptionsTable::default()
        };
        Table::nouvelle(&serveur, s, Some(512), &prompt_de_test, options).systeme()
    };
    let familles_du =
        |texte: &str| -> Value { serde_json::from_str(texte.rsplit("familles=").next().unwrap()).unwrap() };
    let prompt = familles_du(&systeme(nouvelle_session(1, UNIVERS).unwrap()));
    assert_eq!(prompt[0], json!([]));
    assert!(
        prompt[1]["commerce"]
            .as_str()
            .unwrap()
            .starts_with("voir une boutique, acheter")
    );
    assert!(prompt[1].get("magie").is_none());
    let mut s = nouvelle_session(1, UNIVERS).unwrap();
    s.appeler("outils", json!({"famille": familles::COMMERCE}));
    let prompt = familles_du(&systeme(s));
    assert_eq!(prompt[0], json!(["commerce"]));
    assert!(prompt[1].get("commerce").is_none() && prompt[1].get("soins et santé mentale").is_some());
    // Éteintes : le prompt d'avant, sans la section
    let mut s = nouvelle_session(1, UNIVERS).unwrap();
    s.familles = false;
    assert_eq!(familles_du(&systeme(s)), Value::Null);
}
