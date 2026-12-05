//! Le MJ : son prompt système, rempli avec l'univers, le personnage et la scène.
//!
//! Les gabarits sont les fichiers `prompts\*.md` du dépôt, embarqués (`ressources`). Le prompt assemblé est celui
//! de la 0.3 au caractère près : le banc qui qualifie le MJ a été passé dessus.

use indexmap::IndexMap;

use crate::magie::Sort;
use crate::personnage::Personnage;
use crate::ressources;
use crate::univers::{Introuvable, Univers};

pub const PROMPT: &str = "mj.md";
pub const MAGIE: &str = "magie.md";
pub const INTERDITS: &str = "magie_interdite.md";
pub const ECONOMIE: &str = "economie.md";
pub const MONDE: &str = "monde.md";
pub const ALEATOIRE: &str = "aleatoire.md";
pub const OUTILS: &str = "outils.md";
pub const COMBAT_CLASSIQUE: &str = "combat_classique.md";

/// Un prompt du dépôt, lu comme `read_text` de Python : les fins de ligne « \r\n » (ou « \r ») deviennent « \n ».
/// Les prompts sont embarqués à la compilation : un nom de cette liste est toujours là.
fn lire(nom: &str) -> String {
    ressources::prompt(nom)
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Remplace les champs `{nom}` d'un gabarit en une passe, comme `str.format` : un champ remplacé n'est pas relu.
/// Les gabarits du MJ n'ont pas d'accolade doublée.
fn formater(modele: &str, champs: &[(&str, &str)]) -> String {
    let mut sortie = String::with_capacity(modele.len() * 2);
    let mut reste = modele;
    while let Some(debut) = reste.find('{') {
        sortie.push_str(reste.get(..debut).unwrap_or_default());
        let apres = reste.get(debut..).unwrap_or_default();
        let champ = champs.iter().find(|(cle, _)| {
            apres
                .strip_prefix('{')
                .and_then(|a| a.strip_prefix(cle))
                .is_some_and(|a| a.starts_with('}'))
        });
        match champ {
            Some((cle, valeur)) => {
                sortie.push_str(valeur);
                reste = apres.get(cle.len() + 2..).unwrap_or_default();
            }
            None => {
                sortie.push('{');
                reste = apres.get(1..).unwrap_or_default();
            }
        }
    }
    sortie.push_str(reste);
    sortie
}

/// La fiche du personnage pour le MJ : nom, sexe, parcours, motivation, lien, défaut, et son allure s'il en a une.
pub fn presenter(personnage: &Personnage) -> String {
    let p = personnage;
    let sexe = if p.sexe.is_empty() {
        String::new()
    } else {
        format!("{}, ", p.sexe)
    };
    let allure = if p.allure.is_empty() {
        String::new()
    } else {
        format!(" Allure : {}", p.allure)
    };
    format!(
        "{}, {sexe}{}. Motivation : {}. Lien : {}. Défaut : {}.{allure}",
        p.nom, p.parcours, p.motivation, p.lien, p.defaut
    )
}

fn ligne_de_sort(sort: &Sort) -> String {
    let propriete = sort
        .propriete
        .map_or_else(String::new, |p| format!(", {}", p.valeur()));
    format!(
        "- {} : {}, {}{propriete}, {} PM",
        sort.nom,
        sort.effet.valeur(),
        sort.puissance.valeur(),
        sort.cout()
    )
}

/// Les règles des sorts, ceux que connaît le personnage, et ce que la magie ne fait pas (REGLES.md 10). Vide si
/// l'univers n'a pas de magie. Un domaine du personnage inconnu de l'univers est refusé (le `KeyError` de la 0.3).
pub fn presenter_magie(univers: &Univers, personnage: &Personnage) -> Result<String, Introuvable> {
    if !(univers.magie_active && !univers.domaines.is_empty()) {
        return Ok(String::new());
    }
    let sorts = univers.sorts_connus(&personnage.domaines)?;
    let interdits = lire(INTERDITS).replacen("# ", "### ", 1).trim().to_string();
    let liste = |improvisation: bool, vide: &str| {
        let lignes: Vec<String> = sorts
            .iter()
            .filter(|s| s.improvisation == improvisation)
            .map(|s| ligne_de_sort(s))
            .collect();
        if lignes.is_empty() {
            vide.to_string()
        } else {
            lignes.join("\n")
        }
    };
    let domaines = if personnage.domaines.is_empty() {
        "aucun domaine".to_string()
    } else {
        personnage.domaines.join(", ")
    };
    Ok(formater(
        &lire(MAGIE),
        &[
            ("competence", univers.nom_affiche("Magie")),
            ("nom", &personnage.nom),
            ("domaines", &domaines),
            ("sorts", &liste(false, "- aucun")),
            ("improvisations", &liste(true, "- aucune")),
            ("interdits", &interdits),
        ],
    ))
}

/// Les règles de l'argent et du matériel (REGLES.md 13). Vide pour un personnage d'avant l'économie.
pub fn presenter_economie(univers: &Univers, personnage: &Personnage) -> String {
    if personnage.inventaire.is_none() {
        return String::new();
    }
    formater(&lire(ECONOMIE), &[("monnaie", &univers.monnaie)])
}

/// La section « Tes outils » : les familles sous la main, et celles que le MJ peut ouvrir avec ce qu'elles
/// contiennent (voir [`crate::familles`]). `fermees` : famille → son résumé.
pub fn presenter_familles(ouvertes: &[String], fermees: &IndexMap<String, String>) -> String {
    let lignes: Vec<String> = fermees
        .iter()
        .map(|(famille, contenu)| format!("- {famille} : {contenu} ;"))
        .collect();
    let lignes = lignes.join("\n");
    let ouvertes = if ouvertes.is_empty() {
        "aucune pour l'instant".to_string()
    } else {
        ouvertes.join(", ")
    };
    let fermees = if fermees.is_empty() {
        "Fermées : aucune.".to_string()
    } else {
        // la dernière ligne finit par un point, pas par « ; »
        let sans_la_fin: String = {
            let mut caracteres: Vec<char> = lignes.chars().collect();
            caracteres.truncate(caracteres.len().saturating_sub(2));
            caracteres.into_iter().collect()
        };
        format!("Fermées :\n{sans_la_fin}.")
    };
    formater(&lire(OUTILS), &[("ouvertes", &ouvertes), ("fermees", &fermees)])
}

/// Ce que le prompt du MJ dit de la situation, en plus de l'univers et du personnage (les arguments nommés de
/// `prompt_systeme` dans la 0.3, avec leurs valeurs par défaut).
#[derive(Debug, Clone, PartialEq)]
pub struct Situation<'a> {
    /// Ce que le MJ sait de la situation en cours (lieu, PNJ présents…).
    pub scene: &'a str,
    /// Le bloc Mémoire de la campagne.
    pub memoire: &'a str,
    /// Ce que le moteur a gardé des échanges de la session sortis de la conversation.
    pub fil: &'a str,
    /// La campagne a un monde (REGLES.md 15).
    pub monde: bool,
    /// Les tables d'aléatoire du monde sont actives.
    pub aleatoire: bool,
    /// Les familles d'outils : (ouvertes, fermées avec leur résumé) ; `None` sans familles.
    pub familles: Option<(&'a [String], &'a IndexMap<String, String>)>,
    /// Les lignes de pilotage d'un combat mené par le MJ (attaquer, fin_de_tour…) ; faux quand le code mène les
    /// combats à pied (REGLES.md 7.8).
    pub combat_classique: bool,
}

impl Default for Situation<'_> {
    fn default() -> Self {
        Self {
            scene: "",
            memoire: "",
            fil: "",
            monde: false,
            aleatoire: false,
            familles: None,
            combat_classique: true,
        }
    }
}

/// Le prompt du MJ : le gabarit `mj.md` rempli avec l'univers, le personnage et la situation.
pub fn prompt_systeme(
    univers: &Univers,
    personnage: &Personnage,
    situation: &Situation<'_>,
) -> Result<String, Introuvable> {
    let s = situation;
    let combat = if s.combat_classique {
        lire(COMBAT_CLASSIQUE)
    } else {
        String::new()
    };
    let mut economie = presenter_economie(univers, personnage);
    if s.monde {
        economie += &lire(MONDE);
    }
    if s.aleatoire {
        economie += &lire(ALEATOIRE);
    }
    if let Some((ouvertes, fermees)) = s.familles {
        economie += &presenter_familles(ouvertes, fermees);
    }
    let memoire = if s.memoire.is_empty() {
        String::new()
    } else {
        format!("\n## Ce dont tu te souviens\n\n{}\n", s.memoire)
    };
    let scene = if s.scene.is_empty() {
        String::new()
    } else {
        format!("\n## La scène\n\n{}\n", s.scene)
    };
    let fil = if s.fil.is_empty() {
        String::new()
    } else {
        format!(
            "\n## Plus tôt dans cette session\n\nLes premiers échanges de la session sont sortis de la conversation. \
             Le moteur en a gardé les actions du joueur et les résultats :\n\n{}\n",
            s.fil
        )
    };
    let texte = formater(
        &lire(PROMPT),
        &[
            ("univers", &univers.nom),
            ("genre", &univers.genre),
            ("cadre", &univers.cadre),
            ("combat", &combat),
            ("personnage", &presenter(personnage)),
            ("magie", &presenter_magie(univers, personnage)?),
            ("economie", &economie),
            ("memoire", &memoire),
            ("scene", &scene),
            ("fil", &fil),
        ],
    );
    Ok(format!("{}\n", texte.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::familles;
    use crate::personnage::DEBUTANT;
    use crate::univers::tests::{
        cyberpunk, domaines_elara, equipement_kaito, fantasy, fiche_elara, fiche_kaito,
    };

    /// Kaito tel que le banc de la 0.3 le crée et l'équipe (`banc.FICHE_KAITO` : sa sœur s'appelle Hana).
    fn kaito_du_banc(univers: &Univers) -> Personnage {
        let mut fiche = fiche_kaito();
        fiche.lien = "Sa petite sœur Hana, sa seule famille".into();
        let mut kaito = univers
            .creer_personnage("Netrunner", &[], DEBUTANT, &fiche)
            .unwrap();
        univers.equiper(&mut kaito, &equipement_kaito()).unwrap(); // son inventaire : il a l'économie
        kaito
    }

    fn elara(univers: &Univers) -> Personnage {
        univers
            .creer_personnage("Mage", &domaines_elara(), DEBUTANT, &fiche_elara())
            .unwrap()
    }

    fn reference(nom: &str) -> String {
        let chemin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("donnees")
            .join("mj")
            .join(format!("{nom}.txt"));
        std::fs::read_to_string(chemin).unwrap().replace("\r\n", "\n")
    }

    fn noms(liste: &[&str]) -> Vec<String> {
        liste.iter().map(|n| n.to_string()).collect()
    }

    fn resumes(liste: &[&str]) -> IndexMap<String, String> {
        liste
            .iter()
            .map(|f| (f.to_string(), familles::resume(f).unwrap().to_string()))
            .collect()
    }

    // --- test_mj.py ---

    #[test]
    fn prompt_rempli() {
        let univers = cyberpunk();
        let kaito = kaito_du_banc(&univers);
        let situation = Situation {
            scene: "Une ruelle sous la pluie.",
            ..Situation::default()
        };
        let prompt = prompt_systeme(&univers, &kaito, &situation).unwrap();
        assert!(
            prompt.contains("Néo-Tokyo 2087")
                && prompt.contains("Kaito, Netrunner")
                && prompt.contains("Hana")
        );
        assert!(prompt.trim_end().ends_with("Une ruelle sous la pluie."));
        assert!(!prompt.contains('{')); // tous les champs du gabarit sont remplis
    }

    #[test]
    fn prompt_sans_scene() {
        let univers = cyberpunk();
        let prompt = prompt_systeme(&univers, &kaito_du_banc(&univers), &Situation::default()).unwrap();
        assert!(!prompt.contains("## La scène"));
    }

    #[test]
    fn la_magie_seulement_dans_un_univers_qui_en_a() {
        let univers = cyberpunk();
        let prompt = prompt_systeme(&univers, &kaito_du_banc(&univers), &Situation::default()).unwrap();
        assert!(!prompt.contains("## Magie"));
        let fantasy = fantasy();
        let prompt = prompt_systeme(&fantasy, &elara(&fantasy), &Situation::default()).unwrap();
        assert!(prompt.contains("## Magie") && prompt.contains("Trait de feu : attaque, modéré, 3 PM"));
        assert!(!prompt.contains("Lance de glace")); // le Givre n'est pas un de ses domaines
        assert!(prompt.contains("Ce que la magie ne fait pas") && !prompt.contains('{'));
    }

    // --- Le prompt de la 0.3, au caractère près ---

    #[test]
    fn le_prompt_est_celui_de_la_0_3_au_caractere_pres() {
        let neo_tokyo = cyberpunk();
        let kaito = kaito_du_banc(&neo_tokyo);
        let fantasy = fantasy();
        let elara = elara(&fantasy);
        let combat = noms(&[familles::COMBAT]);
        let fermees = resumes(&[familles::COMMERCE, familles::SOINS]);
        let (aucune, rien) = (Vec::new(), IndexMap::new());
        let magie_combat = noms(&[familles::MAGIE, familles::COMBAT]);
        let soins = resumes(&[familles::SOINS]);
        let cas: Vec<(&str, &Univers, &Personnage, Situation<'_>)> = vec![
            (
                "kaito-scene",
                &neo_tokyo,
                &kaito,
                Situation {
                    scene: "Une ruelle sous la pluie.",
                    ..Situation::default()
                },
            ),
            ("kaito-nu", &neo_tokyo, &kaito, Situation::default()),
            (
                "kaito-monde",
                &neo_tokyo,
                &kaito,
                Situation {
                    scene: "Le marché de nuit de Shinjuku.",
                    memoire: "## Souvenirs\n\n- Hana doit 200 crédits.",
                    fil: "- Le joueur a acheté un deck.",
                    monde: true,
                    aleatoire: true,
                    familles: Some((&combat, &fermees)),
                    combat_classique: false,
                },
            ),
            (
                "kaito-monde-classique",
                &neo_tokyo,
                &kaito,
                Situation {
                    monde: true,
                    familles: Some((&aucune, &rien)),
                    ..Situation::default()
                },
            ),
            (
                "kaito-familles-vides",
                &neo_tokyo,
                &kaito,
                Situation {
                    scene: "Une scène.",
                    familles: Some((&aucune, &rien)),
                    combat_classique: false,
                    ..Situation::default()
                },
            ),
            ("elara-magie", &fantasy, &elara, Situation::default()),
            (
                "elara-tout",
                &fantasy,
                &elara,
                Situation {
                    scene: "La forêt de Brume.",
                    memoire: "- Tomas a disparu.",
                    monde: true,
                    aleatoire: true,
                    familles: Some((&magie_combat, &soins)),
                    combat_classique: false,
                    ..Situation::default()
                },
            ),
        ];
        for (nom, univers, perso, situation) in cas {
            let prompt = prompt_systeme(univers, perso, &situation).unwrap();
            assert_eq!(prompt, reference(nom), "{nom}");
        }
    }

    #[test]
    fn un_domaine_inconnu_est_refuse() {
        let fantasy = fantasy();
        let mut elara = elara(&fantasy);
        elara.domaines = noms(&["Chronomancie", "Guérison"]);
        assert!(presenter_magie(&fantasy, &elara).is_err());
    }

    #[test]
    fn la_fiche_dit_le_sexe_et_l_allure() {
        let univers = cyberpunk();
        let mut kaito = kaito_du_banc(&univers);
        assert!(presenter(&kaito).starts_with("Kaito, Netrunner. Motivation"));
        kaito.sexe = "homme".into();
        kaito.allure = "Un manteau trempé".into();
        let fiche = presenter(&kaito);
        assert!(
            fiche.starts_with("Kaito, homme, Netrunner.") && fiche.ends_with(". Allure : Un manteau trempé")
        );
    }
}
