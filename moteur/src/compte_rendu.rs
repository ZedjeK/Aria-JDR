//! Le compte rendu de ce que fait le moteur, en lignes lisibles (🎲 ⚔️ 🧠 🩹…).
//!
//! Les mêmes lignes servent à l'écran du joueur, avant la narration du MJ, et à la fiche du combat en cours
//! (combat.md) : le joueur et le MJ voient exactement la même vérité.
//!
//! Les arguments et le résultat d'un outil sont les objets JSON que la session du MJ échange avec lui. La session
//! (pas encore portée) fournit ce que le compte rendu ne trouve pas dans le résultat par le trait [`Contexte`] :
//! le nom affiché d'une compétence, le nom d'un combattant, la monnaie.

use serde_json::Value;

use crate::economie::montant;
use crate::personnage::Etat;

pub const VERBES: [(&str, &str); 5] = [
    ("deplacer", "se déplace"),
    ("viser", "vise"),
    ("recharger", "recharge"),
    ("degainer", "dégaine"),
    ("garnir", "garnit"),
];
pub const VERBES_INVENTAIRE: [(&str, &str); 3] = [
    ("preparer", "sous la main"),
    ("ranger", "rangé"),
    ("poser", "abandonné"),
];

/// Ce que le compte rendu demande à la session du MJ.
pub trait Contexte {
    /// Le nom qu'une compétence de socle porte dans l'univers (« Perception » → « Vigilance »).
    fn nom_affiche(&self, competence: &str) -> String;
    /// Le nom du combattant de cet identifiant (`session.combattant(qui).nom`).
    fn nom_du_combattant(&self, qui: &str) -> String;
    /// La monnaie de l'univers.
    fn monnaie(&self) -> String;
}

// --- Lire le JSON comme Python l'écrit ------------------------------------------------------------------

/// Une représentation de texte comme `repr()` en Python.
fn repr_texte(texte: &str) -> String {
    let guillemet = if texte.contains('\'') && !texte.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut sortie = String::with_capacity(texte.len() + 2);
    sortie.push(guillemet);
    for c in texte.chars() {
        match c {
            '\\' => sortie.push_str("\\\\"),
            '\n' => sortie.push_str("\\n"),
            '\r' => sortie.push_str("\\r"),
            '\t' => sortie.push_str("\\t"),
            c if c == guillemet => {
                sortie.push('\\');
                sortie.push(c);
            }
            c => sortie.push(c),
        }
    }
    sortie.push(guillemet);
    sortie
}

fn repr(valeur: &Value) -> String {
    match valeur {
        Value::String(s) => repr_texte(s),
        Value::Array(liste) => {
            let elements: Vec<String> = liste.iter().map(repr).collect();
            format!("[{}]", elements.join(", "))
        }
        Value::Object(d) => {
            let elements: Vec<String> = d
                .iter()
                .map(|(cle, v)| format!("{}: {}", repr_texte(cle), repr(v)))
                .collect();
            format!("{{{}}}", elements.join(", "))
        }
        autre => py(Some(autre)),
    }
}

/// Une valeur comme l'écrit `str()` de Python dans une f-string (`None` pour une clé absente).
fn py(valeur: Option<&Value>) -> String {
    match valeur {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(autre) => repr(autre),
    }
}

/// La valeur de cette clé, écrite comme Python l'écrit.
fn s(v: &Value, cle: &str) -> String {
    py(v.get(cle))
}

/// La vérité d'une valeur JSON en Python : `null`, `false`, `0`, `""`, `[]` et `{}` sont faux.
fn vrai(valeur: Option<&Value>) -> bool {
    crate::commerce::vrai(valeur)
}

fn a_la_cle(v: &Value, cle: &str) -> bool {
    v.as_object().is_some_and(|d| d.contains_key(cle))
}

fn entier(v: &Value, cle: &str) -> i64 {
    v.get(cle).and_then(Value::as_i64).unwrap_or(0)
}

/// Une somme d'argent avec sa monnaie, comme `montant(r[cle], r["monnaie"])`.
fn argent(r: &Value, cle: &str, monnaie: &str) -> String {
    montant(entier(r, cle), monnaie)
}

fn liste<'a>(v: &'a Value, cle: &str) -> Vec<&'a Value> {
    v.get(cle)
        .and_then(Value::as_array)
        .map(|l| l.iter().collect())
        .unwrap_or_default()
}

/// « le matin » → « Le matin » (`str.capitalize` de Python).
fn capitaliser(texte: &str) -> String {
    let mut lettres = texte.chars();
    match lettres.next() {
        Some(premiere) => premiere
            .to_uppercase()
            .chain(lettres.as_str().to_lowercase().chars())
            .collect(),
        None => String::new(),
    }
}

fn verbe(table: &[(&str, &'static str)], action: &str) -> String {
    table
        .iter()
        .find(|(a, _)| *a == action)
        .map_or_else(|| action.to_string(), |(_, v)| (*v).to_string())
}

/// Un jet de d100 : « 07 / 55 → réussite ».
pub fn jet(r: &Value) -> String {
    let tirage = match r.get("jet").and_then(Value::as_i64) {
        Some(n) => format!("{n:02}"),
        None => s(r, "jet"),
    };
    format!("{tirage} / {} → {}", s(r, "valeur"), s(r, "degre"))
}

fn objet_vide() -> Value {
    Value::Object(serde_json::Map::new())
}

// --- Le monde -------------------------------------------------------------------------------------------

/// Ce que le joueur voit des mêlées et de sa réputation (REGLES.md 14.4 et 14.6).
pub fn decrire_monde(outil: &str, arguments: &Value, resultat: &Value) -> Vec<String> {
    let vide = objet_vide();
    let a = if arguments.is_object() { arguments } else { &vide };
    let r = resultat;
    if a_la_cle(r, "erreur") {
        return Vec::new();
    }
    let action = a.get("action").and_then(Value::as_str);
    let mut lignes = Vec::new();
    if outil == "melee" && action == Some("preparer") {
        lignes.push(format!(
            "🎲 Préparatif ({}) : {} → +{} au dé de {}",
            s(a, "competence"),
            jet(r),
            s(r, "bonus_au_de"),
            s(r, "pour")
        ));
    }
    if outil == "melee" && action == Some("se_battre") {
        lignes.push(format!(
            "⚔ Mêlée de {} : tu te bats pour {}, contre {}.",
            s(r, "quartier"),
            s(r, "pour"),
            s(r, "contre")
        ));
    }
    if a_la_cle(r, "melee") && outil == "fin_combat" {
        let m = r.get("melee").unwrap_or(&vide);
        let issue = if vrai(m.get("quartier_pris")) {
            format!("{} prend le quartier.", s(m, "vainqueur"))
        } else {
            format!(
                "vainqueur : {} (contrôle {}).",
                s(m, "vainqueur"),
                s(m, "controle")
            )
        };
        lignes.push(format!(
            "⚔ Mêlée de {} : {} contre {} — {issue}",
            s(m, "quartier"),
            s(m, "attaquant"),
            s(m, "defenseur")
        ));
        lignes.extend(
            liste(m, "reputation")
                .into_iter()
                .map(|c| format!("   Réputation — {}", py(Some(c)))),
        );
    }
    if outil == "reputation" {
        lignes.extend(
            liste(r, "changements")
                .into_iter()
                .map(|c| format!("🏳 Réputation — {}", py(Some(c)))),
        );
    }
    if outil == "accepter_mission" && r.get("atouts").is_some_and(Value::is_array) {
        lignes.extend(
            liste(r, "atouts")
                .into_iter()
                .map(|x| format!("🃏 Atout : {}.", s(x, "atout"))),
        );
    }
    if outil == "accepter_mission" {
        let avance = if vrai(r.get("avance")) {
            format!(", dont {} d'avance.", s(r, "avance"))
        } else {
            ".".to_string()
        };
        lignes.push(format!(
            "📜 Mission acceptée : {} Récompense : {} {}{avance}",
            s(r, "texte"),
            s(r, "recompense"),
            s(r, "monnaie")
        ));
    }
    if outil == "clore_fil" && vrai(r.get("monde")) {
        lignes.extend(
            liste(r, "monde")
                .into_iter()
                .map(|c| format!("🏳 {}", py(Some(c)))),
        );
    }
    if outil == "clore_fil" && vrai(r.get("trame")) {
        let t = r.get("trame").unwrap_or(&vide);
        if vrai(t.get("xp_gagnee")) {
            lignes.push(format!("⭐ Mission principale : +{} XP", s(t, "xp_gagnee")));
        }
        if vrai(t.get("cicatrice")) {
            let cicatrice = s(t, "cicatrice");
            let debut = cicatrice.split(" : ").next().unwrap_or("");
            lignes.push(format!("🩸 {}.", capitaliser(debut)));
        }
        if vrai(t.get("fin_de_la_campagne")) {
            let fin = t.get("fin_de_la_campagne").unwrap_or(&vide);
            lignes.push(format!("🏁 Fin de la campagne : {}.", s(fin, "fin")));
        }
    }
    if outil == "indice" && vrai(r.get("indice")) {
        lignes.push(format!("🧩 Indice : {}", s(r, "indice")));
    }
    if outil == "indice" && a_la_cle(r, "jet") {
        lignes.push(format!("🎲 Enquête ({}) : {}", s(a, "competence"), jet(r)));
    }
    lignes
}

// --- Les outils -----------------------------------------------------------------------------------------

/// Les lignes qui montrent un appel d'outil. Rien pour un appel raté ou sans effet.
pub fn decrire(outil: &str, arguments: &Value, resultat: &Value, session: &dyn Contexte) -> Vec<String> {
    let vide = objet_vide();
    let a = if arguments.is_object() { arguments } else { &vide };
    let r = resultat;
    if a_la_cle(r, "erreur") {
        return Vec::new(); // le MJ corrige lui-même ses erreurs d'appel
    }
    let monnaie = s(r, "monnaie");
    let m = monnaie.as_str();
    match outil {
        "test_competence" | "test_caracteristique" => {
            let difficulte = match a.get("difficulte") {
                None => String::new(),
                Some(d) if d.as_str() == Some("normale") => String::new(),
                Some(d) => format!(" ({})", py(Some(d))),
            };
            let nom = if vrai(r.get("competence")) {
                s(r, "competence")
            } else {
                s(r, "caracteristique")
            };
            vec![format!("🎲 {nom}{difficulte} : {}", jet(r))]
        }
        "forcer_jet" => {
            let grave = if vrai(r.get("consequence_grave")) {
                " — conséquence grave !"
            } else {
                ""
            };
            vec![format!("🎲 {}, jet forcé : {}{grave}", s(r, "test"), jet(r))]
        }
        "choc" => {
            if !a_la_cle(r, "jet") {
                return vec![format!("🧠 {} : pas de test.", s(r, "choc"))];
            }
            let perte = if vrai(r.get("perte")) {
                format!(", −{} SM ({})", s(r, "perte"), s(r, "sante_mentale"))
            } else {
                String::new()
            };
            let mut lignes = vec![format!("🧠 {} : Santé mentale {}{perte}", s(r, "choc"), jet(r))];
            if a_la_cle(r, "crise") {
                let crise = r.get("crise").unwrap_or(&vide);
                lignes.push(format!(
                    "   Crise : {} pendant {} rounds.",
                    s(crise, "type"),
                    s(crise, "rounds")
                ));
            }
            if a_la_cle(r, "trouble") {
                lignes.push(format!("   Un trouble s'installe : {}.", s(r, "trouble")));
            }
            if vrai(r.get("folie")) {
                lignes.push("   Tu sombres dans la folie.".to_string());
            }
            lignes
        }
        "soigner" => vec![format!(
            "🩹 Médecine : {}, +{} PV ({})",
            jet(r),
            s(r, "pv_gagnes"),
            s(r, "pv")
        )],
        "repos" => {
            let pm = if a_la_cle(r, "pm") {
                format!(", +{} PM ({})", s(r, "pm_gagnes"), s(r, "pm"))
            } else {
                String::new()
            };
            vec![format!(
                "💤 Repos {} : +{} PV ({}){pm}",
                s(r, "repos"),
                s(r, "pv_gagnes"),
                s(r, "pv")
            )]
        }
        "recuperer_sante_mentale" => {
            let debut = if a_la_cle(r, "jet") {
                format!("🧠 Santé mentale : {}, ", jet(r))
            } else {
                "🧠 ".to_string()
            };
            vec![format!(
                "{debut}+{} SM ({})",
                s(r, "sm_gagnee"),
                s(r, "sante_mentale")
            )]
        }
        "jalon" => vec![format!(
            "⭐ Jalon « {} » : +{} SM, +{} XP",
            s(r, "jalon"),
            s(r, "sm_gagnee"),
            s(r, "xp_gagnee")
        )],
        "point_de_destin" => vec![format!(
            "✨ Point de destin dépensé ({} restants)",
            s(r, "points_destin_restants")
        )],
        "creer_pnj" => {
            let combat = if a_la_cle(a, "combat") {
                s(a, "combat")
            } else {
                s(r, "combat")
            };
            let arme = if vrai(r.get("arme")) {
                format!(", {}", s(r, "arme"))
            } else {
                String::new()
            };
            vec![format!(
                "👤 {} : combat {combat}, {} PV{arme}",
                s(r, "nom"),
                s(r, "pv")
            )]
        }
        "embuscade" => {
            let perception = session.nom_affiche("Perception");
            let issue = if vrai(r.get("joueur_surpris")) {
                " → tu es surpris !"
            } else {
                " → tu les repères à temps."
            };
            vec![format!(
                "🎲 Embuscade : leur Discrétion {}, ta {perception} {}{issue}",
                jet(r.get("discretion").unwrap_or(&vide)),
                jet(r.get("perception").unwrap_or(&vide))
            )]
        }
        "debut_combat" => {
            let ordre: Vec<String> = liste(r, "ordre_initiative")
                .into_iter()
                .map(|q| py(Some(q)))
                .collect();
            vec![format!("⚔️ Combat ! Initiative : {}", ordre.join(", "))]
        }
        "action_combat" => {
            let action = s(r, "action");
            let mut arme = if vrai(a.get("arme")) {
                format!(" ({})", s(a, "arme"))
            } else {
                String::new()
            };
            if action == "garnir" {
                arme = format!(" {} cartouches à la main", s(r, "cartouches_garnies"));
            } else if action == "recharger" && a_la_cle(r, "munitions") {
                arme = format!(" ({} dans l'arme)", s(r, "munitions"));
            }
            vec![format!(
                "⚔️ {} {}{arme}",
                session.nom_du_combattant(&s(r, "qui")),
                verbe(&VERBES, &action)
            )]
        }
        "ouvrir_mission" => {
            let avance = if vrai(r.get("avance")) {
                format!(", {} d'avance", argent(r, "avance", m))
            } else {
                String::new()
            };
            vec![format!(
                "📜 Mission : {} — {} à la clé{avance}",
                s(r, "texte"),
                argent(r, "recompense", m)
            )]
        }
        "clore_fil" if a_la_cle(r, "mission_reussie") => {
            let issue = if vrai(r.get("mission_reussie")) {
                "réussie"
            } else {
                "manquée"
            };
            let verse = if vrai(r.get("recompense_versee")) {
                format!(
                    "+{} (tu as {})",
                    argent(r, "recompense_versee", m),
                    argent(r, "argent", m)
                )
            } else {
                "rien n'est versé".to_string()
            };
            vec![format!("📜 Mission {issue} : {verse}")]
        }
        "fouiller" => {
            let objets: Vec<String> = liste(r, "objets").into_iter().map(|o| py(Some(o))).collect();
            let trouve = if objets.is_empty() {
                "rien d'autre".to_string()
            } else {
                objets.join(", ")
            };
            vec![format!(
                "🔎 Fouille : {} ; à prendre : {trouve}",
                argent(r, "argent_trouve", m)
            )]
        }
        "prendre" => vec![format!(
            "🎒 Pris : {} ({} emplacements)",
            s(r, "pris"),
            s(r, "emplacements")
        )],
        "semaine_de_travail" => {
            let gagne = if vrai(r.get("revenu")) {
                format!("+{}", argent(r, "revenu", m))
            } else {
                "rien gagné".to_string()
            };
            vec![format!(
                "🕐 Une semaine de travail ({} : {}) : {gagne} — {}, tu as {}",
                s(r, "competence"),
                jet(r),
                s(r, "moment"),
                argent(r, "argent", m)
            )]
        }
        "emprunter" => vec![format!(
            "💰 Emprunt : +{}, à rembourser {} par semaine ({} en tout)",
            argent(r, "somme", m),
            argent(r, "echeance_par_semaine", m),
            argent(r, "total_a_rembourser", m)
        )],
        "acheter" => {
            if !vrai(r.get("achete")) {
                return vec![format!("💰 {} : {}", s(a, "objet"), s(r, "raison"))];
            }
            let geste = if vrai(r.get("geste")) {
                format!(" — {}", s(r, "geste"))
            } else {
                String::new()
            };
            vec![format!(
                "💰 Acheté : {} pour {} (reste {}){geste}",
                s(a, "objet"),
                argent(r, "prix", m),
                argent(r, "argent", m)
            )]
        }
        "vendre" => {
            if !vrai(r.get("vendu")) {
                return vec![format!("💰 {} : {}", s(a, "objet"), s(r, "raison"))];
            }
            vec![format!(
                "💰 Vendu : {} pour {} (tu as {})",
                s(a, "objet"),
                argent(r, "prix", m),
                argent(r, "argent", m)
            )]
        }
        "payer" => {
            let sm = if a_la_cle(r, "sm_gagnee") {
                format!(", Santé mentale +{}", s(r, "sm_gagnee"))
            } else {
                String::new()
            };
            vec![format!(
                "💰 {} : −{} (reste {}){sm}",
                capitaliser(&s(a, "service")),
                argent(r, "prix", m),
                argent(r, "argent", m)
            )]
        }
        "commander" => {
            if !vrai(r.get("commande")) {
                return vec![format!("💰 Commande de {} : {}", s(a, "objet"), s(r, "raison"))];
            }
            vec![format!(
                "💰 Commandé : {} pour {}, livré {}",
                s(a, "objet"),
                argent(r, "prix", m),
                s(r, "arrive")
            )]
        }
        "niveau_de_vie" => vec![format!(
            "💰 Niveau de vie : {} ({}), prochaine échéance {}",
            s(r, "visage"),
            s(r, "choisi"),
            s(r, "prochaine_echeance")
        )],
        "inventaire" => {
            let action = s(r, "action");
            if action == "regarnir" {
                let garnies: i64 = r
                    .get("cartouches_garnies")
                    .and_then(Value::as_object)
                    .map(|d| d.values().filter_map(Value::as_i64).sum())
                    .unwrap_or(0);
                return if garnies != 0 {
                    vec![format!("🎒 Chargeurs regarnis : {garnies} cartouches")]
                } else {
                    Vec::new()
                };
            }
            vec![format!(
                "🎒 {} : {}",
                s(a, "objet"),
                verbe(&VERBES_INVENTAIRE, &action)
            )]
        }
        "attaquer" => decrire_attaque(r),
        "lancer_sort" => decrire_sort(r),
        "attaquer_zone" => decrire_zone(r),
        "tirer_arme_montee" => {
            if a_la_cle(r, "cibles") {
                decrire_zone(r)
            } else {
                decrire_attaque(r)
            }
        }
        "tirer_sur_vehicule" => {
            let jet_ = match r.get("attaque") {
                Some(attaque) => format!(" : {}", jet(attaque)),
                None => String::new(),
            };
            let mut lignes = vec![format!(
                "🎯 {} tire sur {} ({}){jet_}",
                s(r, "attaquant"),
                s(r, "vehicule"),
                s(r, "partie")
            )];
            if a_la_cle(r, "structure_perdue") {
                lignes.push(format!(
                    "   → −{} structure (le blindage en arrête {}) → {}",
                    s(r, "structure_perdue"),
                    s(r, "blindage"),
                    s(r, "etat")
                ));
            } else if a_la_cle(r, "attaque") && !vrai(r.get("touche")) {
                lignes.push("   → Raté.".to_string());
            }
            lignes.extend(effets(r, "   → "));
            lignes
        }
        "eperonner" => {
            let mut lignes = vec![format!(
                "🚗 {} éperonne {} : {} contre {}",
                s(r, "attaquant"),
                s(r, "cible"),
                jet(r.get("attaque").unwrap_or(&vide)),
                jet(r.get("defense").unwrap_or(&vide))
            )];
            if vrai(r.get("touche")) {
                let reste = if a_la_cle(r, "pv") {
                    format!(", il reste {} PV", s(r, "pv"))
                } else if a_la_cle(r, "structure_cible") {
                    format!(", structure {}", s(r, "structure_cible"))
                } else {
                    String::new()
                };
                lignes.push(format!(
                    "   → {} dégâts{reste} ; −{} structure pour l'attaquant",
                    s(r, "degats"),
                    s(r, "recul")
                ));
            }
            lignes.extend(effets(r, "   → "));
            lignes
        }
        "lance_fumigenes" => vec![format!(
            "💨 {} : écran de fumée, {} rounds",
            s(r, "vehicule"),
            s(r, "fumee_rounds")
        )],
        "lancer_drone" => vec![format!("🛸 {} lancé ({})", s(r, "drone"), s(r, "mode"))],
        "piloter" => {
            let mut lignes = vec![format!("🚗 {} : Pilotage {}", s(r, "vehicule"), jet(r))];
            if a_la_cle(r, "cale") {
                lignes.push(format!("   → {}", s(r, "cale")));
            }
            if let Some(accident) = r.get("accident") {
                lignes.extend(decrire_accident(accident));
            }
            lignes
        }
        "reparer" => vec![format!(
            "🔧 {} : {} → {:+} structure ({}, {})",
            s(r, "vehicule"),
            jet(r),
            entier(r, "structure_rendue"),
            s(r, "structure"),
            s(r, "etat")
        )],
        "debut_poursuite" => vec![format!(
            "🏁 Poursuite : {} fuit, {}",
            s(r, "fuyard"),
            s(r, "zone")
        )],
        "round_poursuite" => decrire_poursuite(r),
        "fin_poursuite" => {
            let issue = if vrai(r.get("issue")) {
                format!(" : {}", s(r, "issue"))
            } else {
                String::new()
            };
            vec![format!("🏁 Fin de la poursuite{issue}")]
        }
        "poser_implant" => {
            let pose = if vrai(r.get("pose")) {
                format!(
                    " → posé, −{} SM maximum ({})",
                    s(r, "sm_max_perdue"),
                    s(r, "sm_max")
                )
            } else {
                " → pas posé".to_string()
            };
            vec![format!("🦾 {} : {}{pose}", s(r, "implant"), jet(r))]
        }
        "stabiliser" => vec![format!("🩹 Stabiliser : {} → {}", jet(r), s(r, "etat"))],
        "fin_de_tour" => {
            let mut lignes: Vec<String> = liste(r, "sauvegardes")
                .into_iter()
                .map(decrire_sauvegarde)
                .collect();
            lignes.extend(
                liste(r, "tests_des_mourants")
                    .into_iter()
                    .map(|t| format!("💀 {} agonise : Constitution {}", s(t, "qui"), jet(t))),
            );
            if vrai(r.get("nouveau_round")) {
                lignes.push(format!("⚔️ Round {}", s(r, "round")));
            }
            lignes
        }
        "fin_combat" => vec!["⚔️ Fin du combat".to_string()],
        "fin_scene" => {
            let titre = s(a, "titre");
            let mots: Vec<&str> = titre.split_whitespace().collect();
            vec![format!("📖 Souvenir : {}", mots.join(" "))]
        }
        "noter_pnj" => vec![format!("📇 {} : {}", s(r, "nom"), s(r, "attitude"))],
        "ouvrir_fil" => vec![format!("🧵 Nouveau fil : {}", s(r, "texte"))],
        "clore_fil" => vec![format!("🧵 Fil clos : {} → {}", s(r, "texte"), s(r, "issue"))],
        "avancer_temps" => {
            let monnaie = session.monnaie();
            let mut lignes = vec![format!("🕐 {}", s(r, "moment"))];
            for e in liste(r, "echeances") {
                let suite = if vrai(e.get("impayee")) {
                    format!("{} impayés, te voilà à la rue", argent(e, "cout", &monnaie))
                } else {
                    format!(
                        "−{}, il te reste {}",
                        argent(e, "cout", &monnaie),
                        argent(e, "argent", &monnaie)
                    )
                };
                lignes.push(format!(
                    "💰 Jour {}, le coût de la vie ({}) : {suite}",
                    s(e, "jour"),
                    s(e, "niveau_de_vie")
                ));
            }
            lignes.extend(
                liste(r, "commandes_arrivees")
                    .into_iter()
                    .map(|nom| format!("📦 Ta commande est arrivée : {}", py(Some(nom)))),
            );
            lignes
        }
        _ => Vec::new(), // etat : le MJ se renseigne, rien ne change
    }
}

/// Les effets d'un résultat, une ligne chacun.
fn effets(v: &Value, prefixe: &str) -> Vec<String> {
    liste(v, "effets")
        .into_iter()
        .map(|e| format!("{prefixe}{}", py(Some(e))))
        .collect()
}

fn etat_n_est_pas_actif(v: &Value) -> bool {
    v.get("etat").and_then(Value::as_str) != Some(Etat::Actif.valeur())
}

fn decrire_attaque(r: &Value) -> Vec<String> {
    let vide = objet_vide();
    let mut lignes = vec![format!(
        "⚔️ {} attaque {} : {}",
        s(r, "attaquant"),
        s(r, "cible"),
        jet(r.get("attaque").unwrap_or(&vide))
    )];
    if let Some(defense) = r.get("defense") {
        lignes.push(format!("   Défense : {}", jet(defense)));
    }
    if let Some(t) = r.get("touche") {
        let armure = if vrai(t.get("armure")) {
            format!(" (l'armure en arrête {})", s(t, "armure"))
        } else {
            String::new()
        };
        lignes.push(format!(
            "   → {} est touché : {} dégâts{armure}, il reste {} PV",
            s(t, "qui"),
            s(t, "degats"),
            s(t, "pv")
        ));
        if vrai(t.get("blessure_grave")) {
            lignes.push("   → BLESSURE GRAVE !".to_string());
        }
        if let Some(test) = t.get("test_constitution") {
            lignes.push(format!("   → Constitution : {}", jet(test)));
        }
        if etat_n_est_pas_actif(t) {
            lignes.push(format!("   → {} est {}", s(t, "qui"), s(t, "etat")));
        }
    } else if r.get("issue").and_then(Value::as_str) == Some("défenseur") {
        lignes.push("   → Le coup est évité.".to_string());
    } else {
        lignes.push("   → Raté.".to_string());
    }
    lignes.extend(effets(r, "   → "));
    lignes
}

fn decrire_zone(r: &Value) -> Vec<String> {
    let vide = objet_vide();
    let degats = if vrai(r.get("jet_degats")) {
        format!(", {} dégâts", s(r, "jet_degats"))
    } else {
        String::new()
    };
    let mut lignes = vec![format!(
        "💥 {}, {} : {} → {}{degats}",
        s(r, "attaquant"),
        s(r, "arme"),
        jet(r.get("attaque").unwrap_or(&vide)),
        s(r, "issue")
    )];
    lignes.extend(effets(r, "   → "));
    for c in liste(r, "cibles") {
        let esquive = match c.get("esquive") {
            Some(e) => format!(" (esquive {})", jet(e)),
            None => String::new(),
        };
        let qui = s(c, "qui");
        if a_la_cle(c, "pv") {
            let armure = if vrai(c.get("armure")) {
                format!(", l'armure en arrête {}", s(c, "armure"))
            } else {
                String::new()
            };
            lignes.push(format!(
                "   → {qui}{esquive} : {} dégâts{armure}, il reste {} PV",
                s(c, "degats"),
                s(c, "pv")
            ));
            if vrai(c.get("blessure_grave")) {
                lignes.push("   → BLESSURE GRAVE !".to_string());
            }
            if etat_n_est_pas_actif(c) {
                lignes.push(format!("   → {qui} est {}", s(c, "etat")));
            }
        } else if a_la_cle(c, "degats") {
            lignes.push(format!("   → {qui}{esquive} : indemne"));
        }
        if let Some(eclat) = c.get("contre_l_eclat") {
            lignes.push(format!("   → {qui}, Constitution : {}", jet(eclat)));
        }
        lignes.extend(effets(c, &format!("   → {qui} : ")));
    }
    lignes
}

fn decrire_accident(a: &Value) -> Vec<String> {
    let mut lignes = vec![format!(
        "💥 Accident, {} ({}) : −{} structure → {}",
        s(a, "vehicule"),
        s(a, "vitesse"),
        s(a, "structure_perdue"),
        s(a, "etat")
    )];
    for o in liste(a, "occupants") {
        let pv = if a_la_cle(o, "pv") {
            format!(", il reste {} PV", s(o, "pv"))
        } else {
            String::new()
        };
        lignes.push(format!("   → {} : {} dégâts{pv}", s(o, "qui"), s(o, "degats")));
        if a_la_cle(o, "etat") && etat_n_est_pas_actif(o) {
            lignes.push(format!("   → {} est {}", s(o, "qui"), s(o, "etat")));
        }
    }
    lignes
}

fn decrire_poursuite(r: &Value) -> Vec<String> {
    if !a_la_cle(r, "evenement") {
        let issue = if vrai(r.get("issue")) {
            s(r, "issue")
        } else {
            "des poursuivants renoncent".to_string()
        };
        return vec![format!("🏁 Poursuite : {issue}")];
    }
    let vide = objet_vide();
    let mut lignes = vec![format!(
        "🏁 Round {} de poursuite, {} : {}",
        s(r, "round"),
        s(r, "zone"),
        s(r, "evenement")
    )];
    for o in liste(r, "obstacles") {
        lignes.push(format!("   {} : {} → {}", s(o, "qui"), jet(o), s(o, "effet")));
    }
    for d in liste(r, "duels") {
        let jets = match d.get("fuyard") {
            Some(fuyard) => format!(
                "{} contre {}",
                jet(fuyard),
                jet(d.get("jet_poursuivant").unwrap_or(&vide))
            ),
            None => "pas de jet".to_string(),
        };
        let issue = if vrai(d.get("gagnant")) {
            let pluriel = if entier(d, "crans") > 1 { "s" } else { "" };
            format!("{} gagne {} cran{pluriel}", s(d, "gagnant"), s(d, "crans"))
        } else {
            "rien ne bouge".to_string()
        };
        lignes.push(format!(
            "   {} : {jets} → {issue} ({})",
            s(d, "poursuivant"),
            s(d, "distance")
        ));
        lignes.extend(effets(d, "   → "));
    }
    for accident in liste(r, "accidents") {
        lignes.extend(decrire_accident(accident));
    }
    lignes.extend(effets(r, "   → "));
    if vrai(r.get("nouvelle_zone")) {
        lignes.push(format!("   → La poursuite passe : {}", s(r, "nouvelle_zone")));
    }
    if vrai(r.get("issue")) {
        lignes.push(format!("   → Fin : {}", s(r, "issue")));
    }
    lignes
}

fn decrire_sort(r: &Value) -> Vec<String> {
    let vide = objet_vide();
    let mut lignes = vec![format!(
        "✨ {} lance {} ({}) : {}, −{} PM ({})",
        s(r, "lanceur"),
        s(r, "sort"),
        s(r, "puissance"),
        jet(r.get("test").unwrap_or(&vide)),
        s(r, "pm_depenses"),
        s(r, "pm_restants")
    )];
    if vrai(r.get("pv_puises")) {
        lignes.push(format!("   → À court de PM : −{} PV", s(r, "pv_puises")));
    }
    if vrai(r.get("sm_perdue")) {
        lignes.push(format!("   → −{} SM", s(r, "sm_perdue")));
    }
    for c in liste(r, "cibles") {
        let qui = s(c, "qui");
        if a_la_cle(c, "degats") {
            let armure = if vrai(c.get("armure")) {
                format!(" (l'armure en arrête {})", s(c, "armure"))
            } else {
                String::new()
            };
            lignes.push(format!(
                "   → {qui} est touché : {} dégâts{armure}, il reste {} PV",
                s(c, "degats"),
                s(c, "pv")
            ));
            if vrai(c.get("blessure_grave")) {
                lignes.push("   → BLESSURE GRAVE !".to_string());
            }
            if a_la_cle(c, "etat") && etat_n_est_pas_actif(c) {
                lignes.push(format!("   → {qui} est {}", s(c, "etat")));
            }
        } else if a_la_cle(c, "pv_gagnes") {
            lignes.push(format!("   → {qui} : +{} PV", s(c, "pv_gagnes")));
        }
        if vrai(c.get("effet")) {
            lignes.push(format!("   → {qui} : {}", s(c, "effet")));
        }
    }
    if a_la_cle(r, "retour") {
        lignes.push(format!("   → {}", s(r, "retour")));
    }
    lignes
}

fn decrire_sauvegarde(sauvegarde: &Value) -> String {
    let issue = if vrai(sauvegarde.get("fini")) {
        "l'effet s'arrête"
    } else {
        "l'effet continue"
    };
    let degats = if vrai(sauvegarde.get("degats")) {
        format!(", {} dégâts", s(sauvegarde, "degats"))
    } else {
        String::new()
    };
    format!(
        "🔥 {}, {} : sauvegarde {}{degats} → {issue}",
        s(sauvegarde, "qui"),
        s(sauvegarde, "sort"),
        jet(sauvegarde)
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::economie::tests::empreinte;

    /// La session des tests : Kaito, un ganger, l'univers cyberpunk (Perception s'y appelle Vigilance).
    struct SessionDeTest;

    impl Contexte for SessionDeTest {
        fn nom_affiche(&self, competence: &str) -> String {
            if competence == "Perception" {
                "Vigilance".to_string()
            } else {
                competence.to_string()
            }
        }

        fn nom_du_combattant(&self, qui: &str) -> String {
            match qui {
                "joueur" => "Kaito".to_string(),
                "ganger" => "Ganger".to_string(),
                autre => autre.to_string(),
            }
        }

        fn monnaie(&self) -> String {
            "crédits".to_string()
        }
    }

    /// Les appels d'outils du relevé : (outil, arguments, résultat), au moins un par forme de compte rendu.
    const CAS: &str = r#"[
["test_competence", {"competence": "Piratage", "difficulte": "difficile"}, {"competence": "Piratage", "jet": 18, "valeur": 55, "degre": "réussite majeure"}],
["test_caracteristique", {"difficulte": "normale"}, {"caracteristique": "Force", "jet": 7, "valeur": 60, "degre": "réussite"}],
["test_competence", {}, {"erreur": "Compétence inconnue."}],
["forcer_jet", {}, {"test": "Athlétisme", "jet": 99, "valeur": 40, "degre": "maladresse", "consequence_grave": true}],
["choc", {}, {"choc": "Un cadavre"}],
["choc", {}, {"choc": "Une horreur", "jet": 80, "valeur": 50, "degre": "échec", "perte": 4, "sante_mentale": 46, "crise": {"type": "fuite", "rounds": 3}, "trouble": "phobie", "folie": true}],
["choc", {}, {"choc": "Un mort", "jet": 20, "valeur": 50, "degre": "réussite", "perte": 0, "sante_mentale": 50}],
["soigner", {}, {"jet": 30, "valeur": 60, "degre": "réussite", "pv_gagnes": 3, "pv": 9}],
["repos", {}, {"repos": "long", "pv_gagnes": 5, "pv": 12, "pm_gagnes": 2, "pm": 10}],
["repos", {}, {"repos": "court", "pv_gagnes": 1, "pv": 8}],
["recuperer_sante_mentale", {}, {"jet": 44, "valeur": 50, "degre": "réussite", "sm_gagnee": 3, "sante_mentale": 50}],
["recuperer_sante_mentale", {}, {"sm_gagnee": 2, "sante_mentale": 48}],
["jalon", {}, {"jalon": "Le premier contrat", "sm_gagnee": 5, "xp_gagnee": 2}],
["point_de_destin", {}, {"points_destin_restants": 1}],
["creer_pnj", {"combat": 45}, {"nom": "Ganger", "pv": 10, "arme": "Couteau"}],
["creer_pnj", {}, {"nom": "Passant", "combat": 30, "pv": 8, "arme": null}],
["embuscade", {}, {"discretion": {"jet": 40, "valeur": 50, "degre": "réussite"}, "perception": {"jet": 70, "valeur": 55, "degre": "échec"}, "joueur_surpris": true}],
["debut_combat", {}, {"ordre_initiative": ["Kaito", "Ganger"]}],
["action_combat", {"arme": "Pistolet lourd"}, {"qui": "joueur", "action": "degainer"}],
["action_combat", {}, {"qui": "ganger", "action": "garnir", "cartouches_garnies": 5}],
["action_combat", {}, {"qui": "joueur", "action": "recharger", "munitions": 8}],
["ouvrir_mission", {}, {"texte": "Sortir Tanaka.", "recompense": 2000, "avance": 500, "monnaie": "crédits"}],
["ouvrir_mission", {}, {"texte": "Livrer.", "recompense": 500, "avance": 0, "monnaie": "crédits"}],
["clore_fil", {}, {"mission_reussie": true, "recompense_versee": 2000, "argent": 3000, "monnaie": "crédits"}],
["clore_fil", {}, {"mission_reussie": false, "recompense_versee": 0, "argent": 3000, "monnaie": "crédits"}],
["fouiller", {}, {"argent_trouve": 1500, "objets": ["Pistolet léger (5 cartouches)"], "monnaie": "crédits"}],
["fouiller", {}, {"argent_trouve": 0, "objets": [], "monnaie": "crédits"}],
["prendre", {}, {"pris": "Katana", "emplacements": 4.5}],
["semaine_de_travail", {}, {"competence": "Athlétisme", "jet": 45, "valeur": 60, "degre": "réussite", "revenu": 700, "moment": "jour 8, matin", "argent": 1350, "monnaie": "crédits"}],
["semaine_de_travail", {}, {"competence": "Athlétisme", "jet": 95, "valeur": 60, "degre": "échec", "revenu": 0, "moment": "jour 8, matin", "argent": 650, "monnaie": "crédits"}],
["emprunter", {}, {"somme": 2000, "echeance_par_semaine": 200, "total_a_rembourser": 2400, "monnaie": "crédits"}],
["acheter", {"objet": "Katana"}, {"achete": true, "prix": 200, "argent": 800, "geste": "une boîte de cartouches offerte", "monnaie": "crédits"}],
["acheter", {"objet": "Katana"}, {"achete": false, "raison": "il refuse de vendre", "monnaie": "crédits"}],
["vendre", {"objet": "Katana"}, {"vendu": true, "prix": 50, "argent": 50, "monnaie": "crédits"}],
["vendre", {"objet": "Katana"}, {"vendu": false, "raison": "il refuse", "monnaie": "crédits"}],
["payer", {"service": "une soirée de détente"}, {"prix": 200, "argent": 800, "sm_gagnee": 4, "monnaie": "crédits"}],
["commander", {"objet": "Fusil d'assaut"}, {"commande": true, "prix": 5000, "arrive": "jour 3", "monnaie": "crédits"}],
["commander", {"objet": "Fusil d'assaut"}, {"commande": false, "raison": "le contact ne trouve rien", "monnaie": "crédits"}],
["niveau_de_vie", {}, {"visage": "un appartement", "choisi": "confortable", "prochaine_echeance": "jour 8"}],
["inventaire", {}, {"action": "regarnir", "cartouches_garnies": {"Pistolet lourd": 8, "Fusil": 4}}],
["inventaire", {}, {"action": "regarnir", "cartouches_garnies": {}}],
["inventaire", {"objet": "Katana"}, {"action": "ranger"}],
["attaquer", {}, {"attaquant": "Kaito", "cible": "Ganger", "attaque": {"jet": 5, "valeur": 60, "degre": "critique"}, "defense": {"jet": 70, "valeur": 40, "degre": "échec"}, "touche": {"qui": "Ganger", "degats": 9, "armure": 2, "pv": 1, "blessure_grave": true, "test_constitution": {"jet": 30, "valeur": 50, "degre": "réussite"}, "etat": "inconscient"}, "effets": ["sonné"]}],
["attaquer", {}, {"attaquant": "Ganger", "cible": "Kaito", "attaque": {"jet": 60, "valeur": 40, "degre": "échec"}, "issue": "attaquant"}],
["attaquer", {}, {"attaquant": "Ganger", "cible": "Kaito", "attaque": {"jet": 20, "valeur": 40, "degre": "réussite"}, "issue": "défenseur"}],
["lancer_sort", {}, {"lanceur": "Elara", "sort": "Trait de feu", "puissance": "mineure", "test": {"jet": 12, "valeur": 60, "degre": "réussite majeure"}, "pm_depenses": 3, "pm_restants": 7, "pv_puises": 1, "sm_perdue": 2, "cibles": [{"qui": "Ganger", "degats": 6, "armure": 1, "pv": 4, "blessure_grave": true, "etat": "mourant", "effet": "en feu"}, {"qui": "Kaito", "pv_gagnes": 3}], "retour": "Le sort se retourne."}],
["attaquer_zone", {}, {"attaquant": "Kaito", "arme": "Grenade à fragmentation", "attaque": {"jet": 30, "valeur": 60, "degre": "réussite"}, "issue": "réussite", "jet_degats": 6, "effets": ["fumée"], "cibles": [{"qui": "Ganger", "degats": 6, "armure": 0, "pv": 4, "blessure_grave": false, "etat": "actif", "esquive": {"jet": 80, "valeur": 40, "degre": "échec"}, "effets": ["aveuglé"]}, {"qui": "Rat", "degats": 0}, {"qui": "Chef", "contre_l_eclat": {"jet": 50, "valeur": 40, "degre": "échec"}}]}],
["tirer_arme_montee", {}, {"attaquant": "Kaito", "cible": "Drone", "attaque": {"jet": 50, "valeur": 40, "degre": "échec"}, "issue": "attaquant"}],
["tirer_sur_vehicule", {}, {"attaquant": "Kaito", "vehicule": "Citadine", "partie": "pneus", "attaque": {"jet": 30, "valeur": 50, "degre": "réussite"}, "touche": true, "structure_perdue": 4, "blindage": 1, "etat": "endommagé", "effets": ["elle dérape"]}],
["tirer_sur_vehicule", {}, {"attaquant": "Kaito", "vehicule": "Citadine", "partie": "moteur", "attaque": {"jet": 90, "valeur": 50, "degre": "échec"}, "touche": false}],
["eperonner", {}, {"attaquant": "Kaito", "cible": "Ganger", "attaque": {"jet": 30, "valeur": 50, "degre": "réussite"}, "defense": {"jet": 80, "valeur": 40, "degre": "échec"}, "touche": true, "degats": 7, "pv": 3, "recul": 2}],
["eperonner", {}, {"attaquant": "Kaito", "cible": "Fourgon", "attaque": {"jet": 30, "valeur": 50, "degre": "réussite"}, "defense": {"jet": 80, "valeur": 40, "degre": "échec"}, "touche": true, "degats": 7, "structure_cible": 13, "recul": 2, "effets": ["il cale"]}],
["lance_fumigenes", {}, {"vehicule": "Citadine", "fumee_rounds": 3}],
["lancer_drone", {}, {"drone": "Drone de combat", "mode": "autonome"}],
["piloter", {}, {"vehicule": "Moto sportive", "jet": 100, "valeur": 40, "degre": "maladresse", "cale": "le moteur cale", "accident": {"vehicule": "Moto sportive", "vitesse": "rapide", "structure_perdue": 6, "etat": "épave", "occupants": [{"qui": "Kaito", "degats": 5, "pv": 7, "etat": "actif"}, {"qui": "Passager", "degats": 9, "pv": 0, "etat": "mourant"}, {"qui": "Drone", "degats": 3}]}}],
["reparer", {}, {"vehicule": "Citadine", "jet": 30, "valeur": 50, "degre": "réussite", "structure_rendue": 4, "structure": 20, "etat": "intact"}],
["reparer", {}, {"vehicule": "Citadine", "jet": 99, "valeur": 50, "degre": "maladresse", "structure_rendue": -2, "structure": 14, "etat": "endommagé"}],
["debut_poursuite", {}, {"fuyard": "Kaito", "zone": "Autoroute"}],
["round_poursuite", {}, {"issue": "les poursuivants renoncent tous"}],
["round_poursuite", {}, {}],
["round_poursuite", {}, {"round": 1, "zone": "Autoroute", "evenement": "voie dégagée", "obstacles": [{"qui": "Kaito", "jet": 30, "valeur": 50, "degre": "réussite", "effet": "passe"}], "duels": [{"poursuivant": "Ganger", "fuyard": {"jet": 20, "valeur": 50, "degre": "réussite"}, "jet_poursuivant": {"jet": 70, "valeur": 50, "degre": "échec"}, "gagnant": "Kaito", "crans": 2, "distance": "semé", "effets": ["il percute un mur"]}, {"poursuivant": "Rat", "gagnant": null, "crans": 0, "distance": "proche"}], "accidents": [{"vehicule": "Moto", "vitesse": "lente", "structure_perdue": 2, "etat": "intact", "occupants": []}], "effets": ["la pluie redouble"], "nouvelle_zone": "Ruelles", "issue": "semé"}],
["fin_poursuite", {}, {"issue": "semé"}],
["fin_poursuite", {}, {}],
["poser_implant", {}, {"implant": "Neuroport", "jet": 20, "valeur": 70, "degre": "réussite", "pose": true, "sm_max_perdue": 2, "sm_max": 58}],
["poser_implant", {}, {"implant": "Neuroport", "jet": 90, "valeur": 70, "degre": "échec", "pose": false}],
["stabiliser", {}, {"jet": 40, "valeur": 50, "degre": "réussite", "etat": "stable"}],
["fin_de_tour", {}, {"sauvegardes": [{"qui": "Ganger", "sort": "Brûlure", "jet": 60, "valeur": 50, "degre": "échec", "degats": 2, "fini": false}, {"qui": "Rat", "sort": "Brûlure", "jet": 10, "valeur": 50, "degre": "réussite", "degats": 0, "fini": true}], "tests_des_mourants": [{"qui": "Passager", "jet": 70, "valeur": 40, "degre": "échec"}], "nouveau_round": true, "round": 3}],
["fin_combat", {}, {}],
["fin_scene", {"titre": "  Chez   Mori\n le soir "}, {}],
["noter_pnj", {}, {"nom": "Doc Mori", "attitude": "amical"}],
["ouvrir_fil", {}, {"texte": "Une dette envers Mori."}],
["clore_fil", {}, {"texte": "Une dette envers Mori.", "issue": "Réglée."}],
["avancer_temps", {}, {"moment": "jour 8, matin", "echeances": [{"jour": 8, "niveau_de_vie": "modeste", "cout": 350, "argent": 150}, {"jour": 15, "niveau_de_vie": "modeste", "cout": 350, "impayee": true}], "commandes_arrivees": ["Fusil d'assaut"]}],
["etat", {}, {"joueur": {}}],
["inconnu", "pas un objet", {}]
]"#;

    /// Les appels du relevé de `decrire_monde`.
    const CAS_DU_MONDE: &str = r#"[
["melee", {"action": "preparer", "competence": "Piratage"}, {"jet": 12, "valeur": 60, "degre": "réussite majeure", "bonus_au_de": 2, "pour": "Lames"}],
["melee", {"action": "se_battre"}, {"quartier": "B", "pour": "Lames", "contre": "Rats"}],
["fin_combat", {}, {"melee": {"quartier": "B", "attaquant": "Lames", "defenseur": "Rats", "vainqueur": "Lames", "quartier_pris": true, "controle": 5, "reputation": ["Rats : neutre → hostile"]}}],
["fin_combat", {}, {"melee": {"quartier": "C", "attaquant": "Lames", "defenseur": "Rats", "vainqueur": "Rats", "quartier_pris": false, "controle": 6}}],
["reputation", {}, {"changements": ["Helix : neutre → ami"]}],
["reputation", {}, {"erreur": "non"}],
["etat", {}, {}],
["accepter_mission", {}, {"texte": "Voler, pour Helix, à B, contre Rats.", "recompense": 1000, "monnaie": "crédits", "avance": 0}],
["accepter_mission", {}, {"atouts": [{"atout": "des renforts"}, {"atout": "une entrée sûre"}], "texte": "Finir.", "recompense": 20000, "monnaie": "crédits", "avance": 5000}],
["clore_fil", {}, {"monde": ["Helix : neutre → ami", "Rats : neutre → hostile"], "trame": {"xp_gagnee": 2, "cicatrice": "un contact perdu : Mori ne répond plus", "fin_de_la_campagne": {"fin": "contrat réussi"}}}],
["indice", {}, {"indice": "Un reçu au nom de Mori."}],
["indice", {"competence": "Piratage"}, {"jet": 30, "valeur": 75, "degre": "réussite majeure"}],
["indice", "pas un objet", {"jet": 30, "valeur": 75, "degre": "réussite"}]
]"#;

    fn cas(texte: &str) -> Vec<(String, Value, Value)> {
        let liste: Vec<Value> = serde_json::from_str(texte).unwrap();
        liste
            .into_iter()
            .map(|c| (c[0].as_str().unwrap().to_string(), c[1].clone(), c[2].clone()))
            .collect()
    }

    /// Toutes les lignes du relevé, chaque appel suivi de « -- ».
    fn releve(texte: &str, decrire_un: impl Fn(&str, &Value, &Value) -> Vec<String>) -> Vec<String> {
        let mut lignes = Vec::new();
        for (outil, a, r) in cas(texte) {
            lignes.extend(decrire_un(&outil, &a, &r));
            lignes.push("--".to_string());
        }
        lignes
    }

    #[test]
    fn chaque_compte_rendu_est_celui_de_la_0_3() {
        let lignes = releve(CAS, |o, a, r| decrire(o, a, r, &SessionDeTest));
        for attendue in [
            "🎲 Piratage (difficile) : 18 / 55 → réussite majeure",
            "🎲 Force : 07 / 60 → réussite",
            "🎲 Embuscade : leur Discrétion 40 / 50 → réussite, ta Vigilance 70 / 55 → échec → tu es surpris !",
            "📜 Mission : Sortir Tanaka. — 2 000 crédits à la clé, 500 crédits d'avance",
            "🎒 Pris : Katana (4.5 emplacements)",
            "🔧 Citadine : 99 / 50 → maladresse → -2 structure (14, endommagé)",
            "📖 Souvenir : Chez Mori le soir",
            "💰 Jour 15, le coût de la vie (modeste) : 350 crédits impayés, te voilà à la rue",
        ] {
            assert!(lignes.contains(&attendue.to_string()), "{attendue}");
        }
        // Relevé avec le moteur Python de la 0.3 : compte_rendu.decrire(...) sur les mêmes appels
        assert_eq!(
            empreinte(&lignes.join("\n")),
            "3729ffdb58980eae596b11529ad76d53df88092d68f3f1792c23b73ce08a73f5"
        );
    }

    #[test]
    fn chaque_compte_rendu_du_monde_est_celui_de_la_0_3() {
        let lignes = releve(CAS_DU_MONDE, decrire_monde);
        assert!(lignes.contains(&"🩸 Un contact perdu.".to_string()));
        assert!(lignes.contains(&"🎲 Enquête (None) : 30 / 75 → réussite".to_string()));
        // Relevé avec le moteur Python de la 0.3 : compte_rendu.decrire_monde(...) sur les mêmes appels
        assert_eq!(
            empreinte(&lignes.join("\n")),
            "18295cd5d9677528e5ff3e88033602d6a670b2855d9ec83dce9f06e00b5c7626"
        );
    }

    #[test]
    fn une_erreur_ne_se_voit_pas() {
        assert!(
            decrire(
                "test_competence",
                &json!({}),
                &json!({"erreur": "non"}),
                &SessionDeTest
            )
            .is_empty()
        );
        assert!(decrire("etat", &json!({}), &json!({}), &SessionDeTest).is_empty());
    }

    #[test]
    fn le_compte_rendu_des_melees() {
        assert_eq!(
            decrire_monde(
                "reputation",
                &json!({}),
                &json!({"changements": ["Helix : neutre → ami"]})
            ),
            ["🏳 Réputation — Helix : neutre → ami"]
        );
        assert!(decrire_monde("reputation", &json!({}), &json!({"erreur": "non"})).is_empty());
        assert!(decrire_monde("etat", &json!({}), &json!({})).is_empty());
        let fin = json!({"melee": {"quartier": "B", "attaquant": "Lames", "defenseur": "Rats", "vainqueur": "Lames",
                                   "quartier_pris": true, "controle": 5, "reputation": ["Rats : neutre → hostile"]}});
        assert_eq!(
            decrire_monde("fin_combat", &json!({}), &fin),
            [
                "⚔ Mêlée de B : Lames contre Rats — Lames prend le quartier.",
                "   Réputation — Rats : neutre → hostile"
            ]
        );
    }

    #[test]
    fn une_mission_acceptee_et_sa_fin_se_voient() {
        let r = json!({"texte": "Voler, pour Helix, à B, contre Rats.", "recompense": 1000, "monnaie": "crédits",
                       "avance": 0, "retournement_pour_toi_seul": "C'est un piège."});
        assert_eq!(
            decrire_monde("accepter_mission", &json!({}), &r),
            ["📜 Mission acceptée : Voler, pour Helix, à B, contre Rats. Récompense : 1000 crédits."]
        );
        let r = json!({"monde": ["Helix : neutre → ami"], "trame": {"xp_gagnee": 2}});
        assert_eq!(
            decrire_monde("clore_fil", &json!({}), &r),
            ["🏳 Helix : neutre → ami", "⭐ Mission principale : +2 XP"]
        );
        let indice = json!({"indice": "Un reçu au nom de Mori."});
        assert_eq!(
            decrire_monde("indice", &json!({}), &indice),
            ["🧩 Indice : Un reçu au nom de Mori."]
        );
    }

    #[test]
    fn un_jet_s_ecrit_sur_deux_chiffres() {
        assert_eq!(
            jet(&json!({"jet": 5, "valeur": 60, "degre": "critique"})),
            "05 / 60 → critique"
        );
        assert_eq!(
            jet(&json!({"jet": 100, "valeur": 60, "degre": "maladresse"})),
            "100 / 60 → maladresse"
        );
    }
}
