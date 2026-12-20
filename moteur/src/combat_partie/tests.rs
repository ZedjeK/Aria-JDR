//! `test_combat_partie.py` : le MJ qui raconte, ses outils réduits, le passage de main, la fin (REGLES.md 7.8).
//!
//! Le serveur du MJ suit un script ; les dés sont truqués ; les choix du joueur sont scriptés (le `Script` de
//! `combat_joueur`). Ce que le jeu fait autour du combat est ici la fonction `raconter` des tests de la 0.3, qui
//! écrit sur la même console que le combat.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Value, json};

use super::*;
use crate::combat::Pion;
use crate::combat_auto::ModeCombat;
use crate::combat_joueur::tests::Script;
use crate::grille::voisins;
use crate::llm::{Discuter, Options, Replique, ServeurScripte};
use crate::outils::OptionsSession;
use crate::personnage::{DEBUTANT, Etat};
use crate::table::tests::{appel, appels, prompt_de_test, texte};
use crate::table::{BUDGET_RECIT, OptionsTable};
use crate::univers::tests::{cyberpunk, fiche_kaito};

/// Un serveur en panne.
struct EnPanne;

impl Discuter for EnPanne {
    fn discuter(&self, _messages: &[Value], _options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        Err(ErreurLLM::PasDeReponse("essai".into()))
    }
}

/// `session` de test_outils.py : Kaito à Néo-Tokyo, des dés truqués, l'Arasaka en main et la veste renforcée.
fn session(des: &[u32]) -> Session {
    let univers = cyberpunk();
    let kaito = univers
        .creer_personnage("Netrunner", &[], DEBUTANT, &fiche_kaito())
        .unwrap();
    let options = OptionsSession {
        arme: Some("Pistolet lourd Arasaka".into()),
        armure: Some("Veste renforcée".into()),
        ..OptionsSession::default()
    };
    Session::nouvelle(univers, kaito, Des::truques(des), options).unwrap()
}

fn creer_ganger(s: &mut Session, profil: Value) {
    let mut arguments = json!({"identifiant": "ganger", "nom": "Ganger", "camp": "ennemis", "combat": 45,
                               "pv": 10, "arme": "Couteau", "dexterite": 55});
    for (cle, v) in profil.as_object().unwrap() {
        arguments[cle] = v.clone();
    }
    let r = s.appeler("creer_pnj", arguments);
    assert!(r.get("erreur").is_none(), "{r}");
}

fn pion(s: &Session, identifiant: &str) -> Pion {
    let i = s.indice(identifiant).unwrap();
    s.combat.as_ref().unwrap().pion(i).unwrap()
}

/// Kaito contre un ganger, dans une session où le code mène les combats à pied ; sur une carte nue, le ganger au
/// contact de Kaito (ces tests regardent le récit et la main du MJ, pas les positions).
fn combat_a_pied(des: &[u32], rapide: bool) -> Session {
    let mut s = session(des);
    s.combat_par_le_code = true;
    creer_ganger(
        &mut s,
        if rapide {
            json!({"dexterite": 70})
        } else {
            json!({})
        },
    );
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    let (joueur, ganger) = (pion(&s, JOUEUR), pion(&s, "ganger"));
    let carte = s.combat.as_mut().unwrap().carte.as_mut().unwrap();
    carte.terrain.clear();
    let ici = carte.position(&joueur).unwrap();
    let voisin = voisins(ici).into_iter().find(|v| carte.dans(*v)).unwrap();
    carte.positions.insert(ganger, voisin);
    s
}

fn serveur(script: Vec<Replique>) -> ServeurScripte {
    ServeurScripte::new(script)
}

fn fin_combat(moments_forts: &str) -> Replique {
    appels(vec![appel("fin_combat", json!({"moments_forts": moments_forts}))])
}

/// Les outils de la requête `i`.
fn outils_de(serveur: &ServeurScripte, i: usize) -> BTreeSet<String> {
    serveur.recus.borrow()[i]
        .1
        .iter()
        .flatten()
        .map(|o| o["function"]["name"].as_str().unwrap().to_string())
        .collect()
}

/// Le dernier message de la requête `i`.
fn message_de(serveur: &ServeurScripte, i: usize) -> String {
    let recus = serveur.recus.borrow();
    recus[i].0.last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Le combat de la partie, avec ce que le jeu lui donne : une table, une console, de quoi faire parler le MJ.
/// Rend la table (et sa session) et la console, une fois le combat joué.
fn partie<'a>(
    s: Session,
    serveur: &'a dyn Discuter,
    script: Script,
    reglages: ReglagesDeCombat,
) -> (Table<'a>, Rc<RefCell<Script>>) {
    let mut table = Table::nouvelle(serveur, s, Some(512), &prompt_de_test, OptionsTable::default());
    let script = Rc::new(RefCell::new(script));
    {
        let dits = Rc::clone(&script);
        let mut raconter =
            move |t: &mut Table<'a>, jouer: &mut JouerTour<'_, 'a>| -> Result<(), Interrompu> {
                let ligne = match jouer(t) {
                    Ok(tour) => tour.narration,
                    Err(_) => "Le MJ n'a pas répondu.".to_string(),
                };
                dits.borrow_mut().lignes.push(ligne);
                Ok(())
            };
        let console: Rc<RefCell<dyn Console>> = script.clone();
        let mut c = CombatDePartie::nouveau(&mut table, console, &mut raconter, reglages);
        c.ecran.pause = Box::new(|_| {});
        c.jouer().unwrap();
    }
    (table, script)
}

/// Un `raconter` qui joue le tour du MJ sans rien montrer.
fn raconter_sans_rien<'a>() -> impl FnMut(&mut Table<'a>, &mut JouerTour<'_, 'a>) -> Result<(), Interrompu> {
    |t, jouer| {
        let _ = jouer(t);
        Ok(())
    }
}

fn lignes(script: &Rc<RefCell<Script>>) -> Vec<String> {
    script.borrow().lignes.clone()
}

// --- Le prompt ---------------------------------------------------------------------------------------------------

fn systeme(s: Session) -> String {
    let serveur = serveur(Vec::new());
    Table::nouvelle(&serveur, s, Some(512), &prompt_de_test, OptionsTable::default()).systeme()
}

#[test]
fn le_prompt_n_a_plus_les_lignes_de_pilotage_quand_le_code_mene_les_combats() {
    // Le texte du prompt est celui de `mj` : la table lui dit seulement de laisser les lignes de pilotage.
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    assert!(systeme(s).contains("combat_classique=False"));
}

#[test]
fn le_prompt_garde_les_lignes_de_pilotage_pour_un_combat_classique_et_pour_l_ancien_jeu() {
    assert!(systeme(session(&[])).contains("combat_classique=True")); // le banc : le MJ mène
    let mut s = session(&[]);
    s.combat_par_le_code = true;
    creer_ganger(&mut s, json!({"arme": "Grenade à fragmentation"}));
    s.appeler("debut_combat", json!({"pnj": ["ganger"]}));
    assert_eq!(s.mode_combat, Some(ModeCombat::Classique));
    assert!(systeme(s).contains("combat_classique=True"));
}

// --- Le récit ----------------------------------------------------------------------------------------------------

#[test]
fn le_mj_raconte_sans_outils_avec_une_reflexion_courte_et_le_message_de_faits_se_resume() {
    let serveur = serveur(vec![texte("Le ganger fonce, la lame au clair.")]);
    let mut table = Table::nouvelle(
        &serveur,
        combat_a_pied(&[], false),
        Some(512),
        &prompt_de_test,
        OptionsTable::default(),
    );
    let narration = table.raconter_le_combat(
        "[Combat : récit] Le ganger attaque Kaito.",
        "[Combat : le round 1 a été raconté.]",
    );
    assert_eq!(narration, "Le ganger fonce, la lame au clair.");
    assert!(serveur.recus.borrow()[0].1.is_none());
    assert_eq!(*serveur.budgets.borrow(), [Some(BUDGET_RECIT)]);
    assert_eq!(BUDGET_RECIT, 128);
    let n = table.messages.len();
    assert_eq!(
        table.messages[n - 2..],
        [
            json!({"role": "user", "content": "[Combat : le round 1 a été raconté.]"}),
            json!({"role": "assistant", "content": "Le ganger fonce, la lame au clair."})
        ]
    );
}

#[test]
fn un_serveur_muet_ne_laisse_aucune_trace_dans_la_conversation() {
    let mut table = Table::nouvelle(
        &EnPanne,
        combat_a_pied(&[], false),
        Some(512),
        &prompt_de_test,
        OptionsTable::default(),
    );
    let avant = table.messages.clone();
    assert_eq!(table.raconter_le_combat("[Combat : récit] faits", "[résumé]"), "");
    assert_eq!(table.messages, avant);
}

#[test]
fn un_recit_vide_ne_laisse_aucune_trace_non_plus() {
    let serveur = serveur(vec![texte("  ")]);
    let mut table = Table::nouvelle(
        &serveur,
        combat_a_pied(&[], false),
        Some(512),
        &prompt_de_test,
        OptionsTable::default(),
    );
    let avant = table.messages.clone();
    assert_eq!(table.raconter_le_combat("[Combat : récit] faits", "[résumé]"), "");
    assert_eq!(table.messages, avant);
}

// --- Le combat de la partie --------------------------------------------------------------------------------------

#[test]
fn le_mj_raconte_juste_avant_le_menu_du_joueur_avec_les_faits_les_etats_et_le_decor() {
    // Kaito rate son tir ; le ganger rate, et Kaito esquive ; round 2 : un tir
    let s = combat_a_pied(&[90, 90, 50, 70], false);
    let serveur = serveur(vec![
        texte("La lame passe à un souffle de Kaito."),
        fin_combat("Kaito fuit."),
        texte("Fin."),
    ]);
    let script = Script::new(&["Attaquer", "Ganger", "Terminer", "Fuir", "Oui"]);
    let (_, script) = partie(s, &serveur, script, ReglagesDeCombat::default());
    let message = message_de(&serveur, 0);
    assert!(message.starts_with("[Combat : récit]"));
    assert!(message.contains("Kaito attaque Ganger") && message.contains("Ganger attaque Kaito"));
    assert!(
        message.contains("États : Kaito : indemne ; Ganger : indemne.")
            && message.contains("Décor : encombré")
    );
    // pas de PV dans les faits
    assert!(!message.contains("23/23") && !message.split("États").next().unwrap().contains("PV"));
    assert!(
        lignes(&script)
            .join("\n")
            .contains("La lame passe à un souffle de Kaito.")
    );
}

#[test]
fn parler_rend_la_main_au_mj_pour_cette_action_seulement() {
    let s = combat_a_pied(&[1], false); // le jet de base du MJ
    let serveur = serveur(vec![
        appels(vec![appel(
            "test_competence",
            json!({"competence": "Tromperie", "difficulte": "normale"}),
        )]),
        fin_combat("Ils s'arrangent."),
        texte("Le ganger hésite."),
    ]);
    let script = Script::avec_saisies(&["Parler"], &["On peut s'arranger."]);
    let (table, _) = partie(s, &serveur, script, ReglagesDeCombat::default());
    let message = message_de(&serveur, 0);
    assert!(
        message.starts_with("[Combat : action du joueur]") && message.contains("« On peut s'arranger. »")
    );
    assert!(message.contains("(rien de nouveau)")); // aucun récit avant : il n'y avait rien à raconter
    assert!(message.contains("son action mineure") && message.contains("sans attaque ni dégâts"));
    assert!(
        !outils_de(&serveur, 0).contains("attaquer") && outils_de(&serveur, 0).contains("test_competence")
    );
    assert!(table.session.main_du_mj.is_none() && table.session.combat.is_none());
}

#[test]
fn la_fuite_donne_au_mj_la_poursuite_et_de_quoi_l_ouvrir() {
    let s = combat_a_pied(&[], false);
    let serveur = serveur(vec![fin_combat("Kaito s'enfuit."), texte("Kaito détale.")]);
    let (table, _) = partie(
        s,
        &serveur,
        Script::new(&["Fuir", "Oui"]),
        ReglagesDeCombat::default(),
    );
    let message = message_de(&serveur, 0);
    assert!(
        message.starts_with("[Combat : fuite]") && message.contains("Ganger") && message.contains("ganger")
    );
    assert!(message.contains("debut_poursuite") && outils_de(&serveur, 0).contains("debut_poursuite"));
    assert!(table.session.combat.is_none());
}

#[test]
fn une_victoire_se_raconte_puis_le_mj_appelle_fin_combat_seul_outil() {
    let s = combat_a_pied(&[1], false); // Kaito sort un 01 : critique, dégâts maximum
    let serveur = serveur(vec![
        fin_combat("Kaito abat le ganger."),
        texte("Le ganger s'effondre."),
    ]);
    let (table, script) = partie(
        s,
        &serveur,
        Script::new(&["Attaquer", "Ganger"]),
        ReglagesDeCombat::default(),
    );
    let message = message_de(&serveur, 0);
    assert!(message.starts_with("[Combat : fin]") && message.contains("Les ennemis ne tiennent plus"));
    assert!(message.contains("Kaito attaque Ganger") && message.contains("Ganger : à terre"));
    assert_eq!(outils_de(&serveur, 0), BTreeSet::from(["fin_combat".to_string()]));
    let s = &table.session;
    assert!(s.combat.is_none() && s.mode_combat.is_none() && s.main_du_mj.is_none());
    let dits = lignes(&script);
    assert!(dits.contains(&"Le ganger s'effondre.".to_string()));
    assert!(dits.contains(&"\nPlus aucun ennemi ne tient : le combat est fini.".to_string()));
}

#[test]
fn la_carte_du_combat_est_publiee_pendant_le_combat_puis_rangee_a_sa_fin() {
    let s = combat_a_pied(&[1], false);
    let serveur = serveur(vec![
        fin_combat("Kaito abat le ganger."),
        texte("Le ganger s'effondre."),
    ]);
    let (table, script) = partie(
        s,
        &serveur,
        Script::new(&["Attaquer", "Ganger"]),
        ReglagesDeCombat::default(),
    );
    let vues = script.borrow().cartes.clone();
    let premiere = vues[0].as_ref().unwrap();
    assert_eq!(premiere["lieu"], "ruelle");
    assert!(
        premiere["combattants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["camp"] == "joueur")
    );
    assert!(vues.last().unwrap().is_none() && table.session.combat.is_none());
}

#[test]
fn une_defaite_dit_au_mj_de_ne_pas_tuer_le_joueur_et_de_ne_pas_frapper_de_nouveau() {
    let mut s = combat_a_pied(&[], true);
    s.joueur_mut().unwrap().fiche.set_etat(Etat::Inconscient);
    let serveur = serveur(vec![
        fin_combat("Kaito est à terre."),
        texte("Les gangers repartent."),
    ]);
    let (table, _) = partie(s, &serveur, Script::default(), ReglagesDeCombat::default());
    let message = message_de(&serveur, 0);
    assert!(message.contains("hors de combat") && message.contains("Ne dis pas qu'il meurt"));
    assert!(message.contains("sans nouveau coup"));
    assert!(table.session.combat.is_none());
}

#[test]
fn si_le_mj_ne_ferme_pas_le_combat_le_code_le_ferme_avec_ses_propres_moments_forts() {
    let s = combat_a_pied(&[1], false);
    let serveur = serveur(vec![texte("Le ganger s'effondre.")]); // raconte, mais n'appelle pas fin_combat
    let (table, _) = partie(
        s,
        &serveur,
        Script::new(&["Attaquer", "Ganger"]),
        ReglagesDeCombat::default(),
    );
    assert!(table.session.combat.is_none());
    let dernier = table.session.journal.last().unwrap();
    assert!(
        dernier.resultat["souvenir"]
            .as_str()
            .unwrap()
            .contains("Combat contre Ganger, 1 round. Les ennemis ne tenaient plus.")
    );
}

#[test]
fn si_le_serveur_du_mj_tombe_le_combat_se_termine_quand_meme() {
    let s = combat_a_pied(&[1], false);
    let (table, script) = partie(
        s,
        &EnPanne,
        Script::new(&["Attaquer", "Ganger"]),
        ReglagesDeCombat::default(),
    );
    assert!(table.session.combat.is_none());
    assert!(lignes(&script).contains(&"Le MJ n'a pas répondu.".to_string()));
}

// --- Le combat prêté à la boucle, puis repris ----------------------------------------------------------------------

#[test]
fn le_combat_est_prete_au_mj_le_temps_de_son_action_puis_repris_par_la_boucle() {
    // Parler : le MJ joue un jet (les dés du combat, que la session a de nouveau), sans fermer le combat ; la
    // boucle le reprend, Kaito fuit au round suivant, et le MJ ferme le combat.
    let s = combat_a_pied(&[1, 90, 50], false);
    let serveur = serveur(vec![
        appels(vec![appel(
            "test_competence",
            json!({"competence": "Tromperie", "difficulte": "normale"}),
        )]),
        texte("Le ganger hésite, puis attaque."),
        texte("La lame du ganger fend le vide."),
        fin_combat("Kaito fuit."),
        texte("Kaito détale."),
    ]);
    let script = Script::avec_saisies(&["Parler", "Terminer", "Fuir", "Oui"], &["On peut s'arranger."]);
    let (table, _) = partie(s, &serveur, script, ReglagesDeCombat::default());
    let recus = serveur.recus.borrow();
    // le jet du MJ a été joué avec le combat dans la session : outils d'un combat à pied, jet réussi (01)
    let resultat: Value =
        serde_json::from_str(recus[1].0.last().unwrap()["content"].as_str().unwrap()).unwrap();
    assert_eq!(resultat["jet"], 1);
    assert!(recus.iter().any(|r| {
        r.0.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .starts_with("[Combat : fuite]")
    }));
    drop(recus);
    let s = &table.session;
    assert!(s.combat.is_none() && s.mode_combat.is_none());
    assert_eq!(
        s.journal.iter().filter(|e| e.outil == "test_competence").count(),
        1
    );
}

#[test]
fn quand_le_joueur_arrete_la_partie_le_combat_revient_a_la_session() {
    let s = combat_a_pied(&[90], false);
    let serveur = serveur(Vec::new());
    let mut table = Table::nouvelle(&serveur, s, Some(512), &prompt_de_test, OptionsTable::default());
    // une console qui arrête dès qu'on lui pose une question
    let console: Rc<RefCell<dyn Console>> = Rc::new(RefCell::new(crate::console::ConsoleScriptee::default()));
    let mut raconter = raconter_sans_rien();
    let mut c = CombatDePartie::nouveau(&mut table, console, &mut raconter, ReglagesDeCombat::default());
    c.ecran.pause = Box::new(|_| {});
    assert_eq!(c.jouer(), Err(ArretDuCombat::Interrompu(Interrompu)));
    let s = &table.session;
    assert!(s.combat.is_some() && s.a_pied() && s.indice(JOUEUR).is_some());
}

// --- Les réglages ------------------------------------------------------------------------------------------------

#[test]
fn recit_a_la_fin_ne_parle_pas_avant_les_menus() {
    let s = combat_a_pied(&[90, 90, 50], false);
    let serveur = serveur(vec![fin_combat("Kaito fuit."), texte("Fin.")]);
    let reglages = ReglagesDeCombat {
        recit: Recit::ALaFin,
        ..ReglagesDeCombat::default()
    };
    partie(
        s,
        &serveur,
        Script::new(&["Attaquer", "Ganger", "Terminer", "Fuir", "Oui"]),
        reglages,
    );
    assert_eq!(serveur.recus.borrow().len(), 2); // la fuite : appel et réponse ; aucun récit de round avant
    let message = message_de(&serveur, 0);
    assert!(message.starts_with("[Combat : fuite]"));
    assert!(message.contains("Kaito attaque Ganger")); // les faits attendent le prochain appel
}

#[test]
fn sans_recit_le_mj_ne_dit_rien_et_le_code_ecrit_les_moments_forts() {
    let s = combat_a_pied(&[1], false);
    let serveur = serveur(Vec::new());
    let reglages = ReglagesDeCombat {
        recit: Recit::Aucun,
        ..ReglagesDeCombat::default()
    };
    let (table, _) = partie(s, &serveur, Script::new(&["Attaquer", "Ganger"]), reglages);
    assert!(serveur.recus.borrow().is_empty() && table.session.combat.is_none());
}

#[test]
fn le_mj_ne_recoit_jamais_les_pv_des_ennemis_meme_si_le_joueur_les_voit() {
    // Kaito touche, 1d10 = 3 (+1) : 4 dégâts sur 10 PV, sans blessure grave ; le ganger joue ensuite et rate (90,
    // défense 50), puis Kaito fuit au round 2
    let s = combat_a_pied(&[30, 3, 90, 50], false);
    let serveur = serveur(vec![
        texte("Le ganger encaisse."),
        fin_combat("Kaito fuit."),
        texte("Fin."),
    ]);
    let script = Script::new(&["Attaquer", "Ganger", "Terminer", "Fuir", "Oui"]);
    let reglages = ReglagesDeCombat {
        pv_exacts: true,
        ..ReglagesDeCombat::default()
    };
    let (_, script) = partie(s, &serveur, script, reglages);
    assert!(lignes(&script).join("\n").contains("PV 10 → 6"));
    let mut recus = message_de(&serveur, 0);
    if serveur.recus.borrow().len() > 1 {
        recus.push_str(&message_de(&serveur, 1));
    }
    assert!(!recus.contains("PV 10") && !recus.contains("10 → 6"));
}

#[test]
fn les_reglages_de_combat_se_lisent_avec_tolerance() {
    assert_eq!(
        ReglagesDeCombat::depuis_json(&Value::Null),
        ReglagesDeCombat::default()
    );
    assert_eq!(
        ReglagesDeCombat::depuis_json(
            &json!({"recit": "fin", "pv_exacts": true, "choisir_sa_defense": true})
        ),
        ReglagesDeCombat {
            recit: Recit::ALaFin,
            pv_exacts: true,
            choisir_sa_defense: true,
            pnj_par_le_llm: false
        }
    );
    assert_eq!(
        ReglagesDeCombat::depuis_json(&json!({"recit": "n'importe quoi", "pv_exacts": "oui"})),
        ReglagesDeCombat::default()
    );
}

#[test]
fn l_interrupteur_du_plan_ne_branche_le_planificateur_que_s_il_est_allume() {
    for (reglages, attendu) in [
        (ReglagesDeCombat::default(), false),
        (
            ReglagesDeCombat {
                pnj_par_le_llm: true,
                ..ReglagesDeCombat::default()
            },
            true,
        ),
    ] {
        let s = combat_a_pied(&[1], false); // Kaito joue le premier et abat le ganger : le plan n'est jamais demandé
        let serveur = serveur(vec![fin_combat("Fin."), texte("Le ganger s'effondre.")]);
        let mut table = Table::nouvelle(&serveur, s, Some(512), &prompt_de_test, OptionsTable::default());
        let script: Rc<RefCell<dyn Console>> = Rc::new(RefCell::new(Script::new(&["Attaquer", "Ganger"])));
        let mut raconter = raconter_sans_rien();
        let mut c = CombatDePartie::nouveau(&mut table, script, &mut raconter, reglages);
        c.ecran.pause = Box::new(|_| {});
        let ids = Rc::new(RefCell::new(identifiants(&c.table.session)));
        assert_eq!(c.planificateur(&ids).is_some(), attendu);
        c.jouer().unwrap();
        assert!(table.session.combat.is_none());
    }
}

#[test]
fn le_plan_du_llm_est_eteint_par_defaut_et_se_lit_dans_les_reglages() {
    assert!(!ReglagesDeCombat::default().pnj_par_le_llm);
    assert!(ReglagesDeCombat::depuis_json(&json!({"pnj_par_le_llm": true})).pnj_par_le_llm);
    assert!(!ReglagesDeCombat::depuis_json(&json!({"pnj_par_le_llm": "oui"})).pnj_par_le_llm);
}

#[test]
fn un_gabarit_se_remplit_en_un_seul_passage() {
    assert_eq!(
        remplir("{a} et {b}", &[("a", "{b}"), ("b", "deux")]),
        "{b} et deux"
    );
    assert_eq!(remplir("{inconnu} {a}", &[("a", "x")]), "{inconnu} x");
}

// --- Les positions du récit (#110) ----------------------------------------------------------------------------------

#[test]
fn les_distances_du_recit_se_disent_en_mots() {
    assert_eq!(distance_en_mots(1), "au contact");
    assert_eq!(distance_en_mots(3), "tout près");
    assert_eq!(distance_en_mots(4), "tout près");
    assert_eq!(distance_en_mots(7), "à quelques mètres");
    assert_eq!(distance_en_mots(12), "à bonne distance");
    assert_eq!(distance_en_mots(40), "loin");
}

#[test]
fn le_recit_recoit_les_positions_de_fin_de_round() {
    // Kaito (0) en (2, 5), le ganger (1) en (9, 5) : à 7 cases
    let (_, mut c) = crate::combat_joueur::tests::partie_sur_carte(&[]);
    assert_eq!(
        positions(&c, 0),
        "Positions maintenant : Ganger à quelques mètres.\n"
    );
    // il s'est approché : c'est sa position de maintenant qui compte, pas celle d'un fait de passage
    let carte = c.carte.as_mut().unwrap();
    carte
        .positions
        .insert(Pion::nouveau(1, "Ganger"), crate::grille::case(6, 5));
    assert_eq!(positions(&c, 0), "Positions maintenant : Ganger tout près.\n");
    // sans carte : rien
    c.carte = None;
    assert_eq!(positions(&c, 0), "");
}

#[test]
fn le_message_du_recit_porte_les_positions_et_la_consigne() {
    let message = remplir(
        MESSAGE_RECIT,
        &[
            ("faits", "  Ganger se déplace : le voilà à 3 cases."),
            ("etats", "Kaito : indemne ; Ganger : indemne"),
            ("positions", "Positions maintenant : Ganger tout près.\n"),
            ("decor", "encombré"),
        ],
    );
    assert!(message.contains("États : Kaito : indemne ; Ganger : indemne.\nPositions maintenant : Ganger tout près.\nDécor : encombré."));
    assert!(message.contains("ni cases") && message.contains("jamais plus grave que l'état"));
    // sans carte, pas de ligne vide
    let sans = remplir(
        MESSAGE_RECIT,
        &[("faits", "f"), ("etats", "e"), ("positions", ""), ("decor", "d")],
    );
    assert!(sans.contains("États : e.\nDécor : d."));
}
