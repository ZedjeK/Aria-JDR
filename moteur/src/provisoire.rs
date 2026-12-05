//! Ce que les lieux et les rencontres prennent à `monde.py` et à `pnj.py`, qui ne sont pas encore portés.
//!
//! Ce sont les mêmes fonctions que dans le Python, reprises telles quelles (mêmes règles, mêmes dés) et limitées à
//! ce dont `lieux` et `rencontres` ont besoin : la réputation, qui domine un district, quels quartiers sont
//! disputés, la contraction « à le » → « au » (REGLES.md 15), les rôles et les traits des PNJ (REGLES.md 15.2). Quand
//! `monde` et `pnj` seront portés, ce module disparaît : ses appelants passent à `crate::monde` et `crate::pnj`.
//!
//! Il garde aussi, pour les tests, le petit monde et les dés imposés de `tests\test_monde.py`.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value;

use crate::des::Des;
use crate::noms::choisir;
use crate::personnage::Dict;
use crate::ressources;

// --- monde.py -------------------------------------------------------------------------------------------------

pub(crate) const GANG: &str = "gang";
pub(crate) const AUTORITES: &str = "autorités";
pub(crate) const MILICE: &str = "milice ou culte";
pub(crate) const HORS_LA_LOI: [&str; 2] = [GANG, MILICE];

pub(crate) const RECHERCHE: &str = "recherché";
pub(crate) const HOSTILE: &str = "hostile";
pub(crate) const NEUTRE: &str = "neutre";
pub(crate) const AMI: &str = "ami";
pub(crate) const MEMBRE: &str = "membre";

const CONTRACTIONS: [(&str, &str); 8] = [
    ("à le ", "au "),
    ("à les ", "aux "),
    ("de le ", "du "),
    ("de les ", "des "),
    ("À le ", "Au "),
    ("À les ", "Aux "),
    ("De le ", "Du "),
    ("De les ", "Des "),
];

/// Un caractère de mot, au sens de `\w` des expressions régulières de Python.
fn de_mot(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `re.sub(r"\b" + motif, par, texte)` : le motif commence par une lettre, il ne compte qu'en début de mot.
fn remplacer(texte: &str, motif: &str, par: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut precedent: Option<char> = None;
    let mut saut = 0usize;
    for (i, c) in texte.char_indices() {
        if i >= saut {
            let suite = texte.get(i..).unwrap_or_default();
            if suite.starts_with(motif) && !precedent.is_some_and(de_mot) {
                sortie.push_str(par);
                saut = i + motif.len();
            } else {
                sortie.push(c);
            }
        }
        precedent = Some(c);
    }
    sortie
}

/// « à le Canal noir » → « au Canal noir » : les noms de la carte portent leur article.
pub(crate) fn contracter(texte: &str) -> String {
    CONTRACTIONS
        .iter()
        .fold(texte.to_string(), |t, (motif, par)| remplacer(&t, motif, par))
}

/// « à B », « au Canal noir ».
pub(crate) fn a(nom: &str) -> String {
    contracter(&format!("à {nom}"))
}

/// « de Rats », « des Chromés ».
pub(crate) fn de(nom: &str) -> String {
    contracter(&format!("de {nom}"))
}

fn objet(valeur: Option<&Value>) -> Option<&Dict> {
    valeur.and_then(Value::as_object)
}

fn texte(valeur: Option<&Value>) -> &str {
    valeur.and_then(Value::as_str).unwrap_or_default()
}

fn textes(valeur: Option<&Value>) -> Vec<String> {
    valeur
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Le quartier où est le joueur.
pub(crate) fn ici(etat: &Dict) -> String {
    texte(etat.get("ici")).to_string()
}

/// Les quartiers de la carte, dans l'ordre de l'état.
pub(crate) fn quartiers(etat: &Dict) -> Vec<String> {
    objet(etat.get("quartiers"))
        .map(|q| q.keys().cloned().collect())
        .unwrap_or_default()
}

fn quartier<'a>(etat: &'a Dict, nom: &str) -> Option<&'a Dict> {
    objet(objet(etat.get("quartiers"))?.get(nom))
}

/// La faction qui tient le quartier.
pub(crate) fn maitre(etat: &Dict, nom: &str) -> String {
    texte(quartier(etat, nom).and_then(|q| q.get("maitre"))).to_string()
}

/// Les quartiers voisins.
pub(crate) fn voisins(etat: &Dict, nom: &str) -> Vec<String> {
    textes(quartier(etat, nom).and_then(|q| q.get("voisins")))
}

/// Le district du quartier.
pub(crate) fn district(etat: &Dict, nom: &str) -> String {
    texte(quartier(etat, nom).and_then(|q| q.get("district"))).to_string()
}

/// Les districts et leurs quartiers, dans l'ordre de l'état.
pub(crate) fn districts(etat: &Dict) -> Vec<(String, Vec<String>)> {
    objet(etat.get("districts"))
        .map(|d| {
            d.iter()
                .map(|(nom, membres)| (nom.clone(), textes(Some(membres))))
                .collect()
        })
        .unwrap_or_default()
}

fn faction<'a>(etat: &'a Dict, nom: &str) -> Option<&'a Dict> {
    objet(objet(etat.get("factions"))?.get(nom))
}

/// Le chef d'une faction, s'il en a un.
pub(crate) fn chef(etat: &Dict, nom: &str) -> Option<String> {
    let chef = texte(faction(etat, nom)?.get("chef"));
    (!chef.is_empty()).then(|| chef.to_string())
}

/// Deux factions se battent si l'une est la rivale désignée de l'autre, si ce sont deux bandes hors la loi, ou si
/// l'une est hors la loi et l'autre représente les autorités.
pub(crate) fn hostiles(etat: &Dict, a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    let (fa, fb) = (faction(etat, a), faction(etat, b));
    let rivale = |f: Option<&Dict>| texte(f.and_then(|f| f.get("rivale"))).to_string();
    if rivale(fa) == b || rivale(fb) == a {
        return true;
    }
    let types: BTreeSet<&str> = [fa, fb]
        .into_iter()
        .map(|f| texte(f.and_then(|f| f.get("type"))))
        .collect();
    let hors_la_loi = |t: &&str| HORS_LA_LOI.contains(t);
    types.iter().all(hors_la_loi) || (types.contains(AUTORITES) && types.iter().any(hors_la_loi))
}

/// Les factions hostiles qui tiennent un quartier voisin : celles qui peuvent l'attaquer.
pub(crate) fn attaquants(etat: &Dict, nom: &str) -> Vec<String> {
    let maitre_ici = maitre(etat, nom);
    let trouves: BTreeSet<String> = voisins(etat, nom)
        .iter()
        .map(|v| maitre(etat, v))
        .filter(|m| hostiles(etat, &maitre_ici, m))
        .collect();
    trouves.into_iter().collect()
}

/// Vrai si une faction voisine peut attaquer le quartier.
pub(crate) fn dispute(etat: &Dict, nom: &str) -> bool {
    !attaquants(etat, nom).is_empty()
}

/// La faction qui tient plus de la moitié des quartiers du district ; `None` : la guerre y est ouverte.
pub(crate) fn domine(etat: &Dict, nom_du_district: &str) -> Option<String> {
    let membres = districts(etat)
        .into_iter()
        .find(|(nom, _)| nom == nom_du_district)
        .map(|(_, membres)| membres)
        .unwrap_or_default();
    let mut compte: IndexMap<String, usize> = IndexMap::new();
    for q in &membres {
        *compte.entry(maitre(etat, q)).or_insert(0) += 1;
    }
    let (faction, nombre) = compte.into_iter().max_by(|x, y| (x.1, &x.0).cmp(&(y.1, &y.0)))?;
    (nombre * 2 > membres.len()).then_some(faction)
}

/// La réputation du joueur chez une faction (neutre par défaut).
pub(crate) fn reputation(etat: &Dict, nom: &str) -> String {
    objet(etat.get("reputation"))
        .and_then(|r| r.get(nom))
        .and_then(Value::as_str)
        .unwrap_or(NEUTRE)
        .to_string()
}

// --- pnj.py ---------------------------------------------------------------------------------------------------

pub(crate) const FAIBLE: &str = "faible";
pub(crate) const MOYENNE: &str = "moyenne";
pub(crate) const FORTE: &str = "forte";
pub(crate) const ELITE: &str = "élite";
/// Les menaces, de la plus basse à la plus haute.
pub(crate) const ORDRE: [&str; 4] = [FAIBLE, MOYENNE, FORTE, ELITE];

/// Un rôle de PNJ, réduit à ce que les lieux et les rencontres en lisent.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Role {
    pub nom: String,
    #[serde(default)]
    pub min: Option<String>,
    #[serde(default)]
    pub max: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Roles {
    roles: IndexMap<String, Vec<Role>>,
    caracteres: Vec<String>,
    signes: IndexMap<String, Vec<String>>,
}

fn roles_charges() -> &'static Roles {
    static B: OnceLock<Roles> = OnceLock::new();
    B.get_or_init(|| ressources::lire_bibliotheque("roles.json").unwrap_or_default())
}

fn du_genre<'a, T>(table: &'a IndexMap<String, Vec<T>>, genre: &str) -> &'a [T] {
    table
        .get(genre)
        .or_else(|| table.get("generique"))
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Les rôles du genre ; ceux du jeu générique sinon.
pub(crate) fn roles(genre: &str) -> &'static [Role] {
    du_genre(&roles_charges().roles, genre)
}

/// Un rôle du genre, par son nom.
pub(crate) fn role(genre: &str, nom: &str) -> Option<&'static Role> {
    roles(genre).iter().find(|r| r.nom == nom)
}

/// Le rang d'une menace dans l'ordre (0 pour faible).
pub(crate) fn rang(menace: &str) -> usize {
    ORDRE.iter().position(|m| *m == menace).unwrap_or(0)
}

/// Un caractère et un signe physique, dans cet ordre de dés.
pub(crate) fn traits(genre: &str, des: &mut Des) -> (String, String) {
    let b = roles_charges();
    let caractere = choisir(des, &b.caracteres).cloned().unwrap_or_default();
    let signe = choisir(des, du_genre(&b.signes, genre))
        .cloned()
        .unwrap_or_default();
    (caractere, signe)
}

// --- tests\test_monde.py --------------------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod essais {
    use serde_json::json;

    use super::NEUTRE;
    use crate::des::Des;
    use crate::personnage::Dict;

    /// Les dés imposés des tests Python (`Imposes`) : les valeurs données, puis des 1.
    pub(crate) fn imposes(valeurs: &[u32]) -> Des {
        let mut toutes = valeurs.to_vec();
        toutes.resize(valeurs.len() + 5000, 1);
        Des::truques(&toutes)
    }

    /// Quatre quartiers en ligne : A (Lames) — B (Rats) — C (Rats) — D (Helix). Les Rats dominent le Nord.
    pub(crate) fn petit() -> Dict {
        let q = |district: &str, voisins: &[&str], maitre: &str, controle: i64| {
            json!({"district": district, "voisins": voisins, "maitre": maitre, "controle": controle,
                   "attaque": null, "attaquant": null})
        };
        let etat = json!({
            "districts": {"Nord": ["A", "B", "C"], "Sud": ["D"]},
            "quartiers": {"A": q("Nord", &["B"], "Lames", 6), "B": q("Nord", &["A", "C"], "Rats", 3),
                          "C": q("Nord", &["B", "D"], "Rats", 8), "D": q("Sud", &["C"], "Helix", 7)},
            "factions": {"Lames": {"type": "gang", "chef": "Rin", "rivale": "Rats"},
                         "Rats": {"type": "gang", "chef": "Nour", "rivale": "Lames"},
                         "Helix": {"type": "corporation", "chef": "Vera", "rivale": ""}},
            "reputation": {"Lames": NEUTRE, "Rats": NEUTRE, "Helix": NEUTRE}, "ici": "D", "journal": [], "lu": 0,
            "genre": "Cyberpunk", "en_cours": [], "vus": {},
            "evenements": {"quartier": 999, "ville": 999, "monde": 999},
            "offres": [], "prochaines_offres": 999
        });
        match etat {
            serde_json::Value::Object(etat) => etat,
            _ => Dict::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::essais::petit;
    use super::*;

    #[test]
    fn les_articles_se_contractent() {
        assert_eq!(a("le Canal noir"), "au Canal noir");
        assert_eq!(de("les Chromés"), "des Chromés");
        assert_eq!(de("Rats"), "de Rats");
        assert_eq!(a("B"), "à B");
        assert_eq!(
            contracter("Va à le port, puis à les docks"),
            "Va au port, puis aux docks"
        );
        assert_eq!(contracter("voilà le port"), "voilà le port"); // « à » n'y commence pas un mot
    }

    #[test]
    fn qui_domine_et_qui_est_dispute_dans_le_petit_monde() {
        let etat = petit();
        assert_eq!(domine(&etat, "Nord").as_deref(), Some("Rats"));
        assert_eq!(domine(&etat, "Sud").as_deref(), Some("Helix"));
        assert!(dispute(&etat, "A") && dispute(&etat, "B") && !dispute(&etat, "D"));
        assert_eq!(attaquants(&etat, "B"), ["Lames"]);
        assert_eq!(reputation(&etat, "Helix"), NEUTRE);
        assert_eq!(reputation(&etat, "Inconnue"), NEUTRE);
    }

    #[test]
    fn les_roles_et_les_traits_se_lisent() {
        assert_eq!(
            role("Cyberpunk", "chef").and_then(|r| r.min.as_deref()),
            Some(FORTE)
        );
        assert_eq!(rang(ELITE), 3);
        let mut des = essais::imposes(&[]);
        let (caractere, signe) = traits("Cyberpunk", &mut des);
        assert_eq!(caractere, "méfiant");
        assert_eq!(signe, "un œil cybernétique qui ne cligne pas");
    }
}
