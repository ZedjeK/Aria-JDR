//! La carte de combat en cases hexagonales (REGLES.md 7.11) : distances, déplacements, ligne de tir et couvert.
//!
//! Les cases ont des coordonnées axiales (q, r), « pointe en haut ». La carte est un rectangle de colonnes et de
//! lignes décalées (une ligne sur deux est décalée d'une demi-case) : [`case`] donne la case d'une colonne et d'une
//! ligne, [`colonne_ligne`] fait l'inverse. Le module ne connaît pas les règles du combat : il dit qui est où,
//! combien de cases les séparent, par où on passe et ce qui se trouve sur la ligne de tir. Le combat s'en sert pour
//! la portée et le couvert.
//!
//! La carte ne sait pas ce qu'est un combattant : elle range chacun sous une clé `K` (le combattant lui-même, son
//! identifiant…), que le combat choisit. Deux clés égales désignent le même combattant.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashSet};
use std::fmt;
use std::hash::Hash;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::equipement::Portee;

/// Les coordonnées axiales (q, r) d'une case.
pub type Case = (i32, i32);

/// Les six directions, d'une case à ses voisines.
pub const VOISINS: [Case; 6] = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];
/// Les cases d'un déplacement (REGLES.md 7.11).
pub const CASES_PAR_DEPLACEMENT: i32 = 6;
pub const METRES_PAR_CASE: f64 = 1.5;
/// Pour départager une ligne qui passe pile entre deux cases.
const DECALAGE: f64 = 1e-6;

/// Ce qui occupe une case, en plus des combattants (REGLES.md 7.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Terrain {
    /// Caisse, muret, véhicule : couvert partiel.
    #[serde(rename = "obstacle bas")]
    Bas,
    /// Véhicule blindé, barricade renforcée : couvert lourd.
    #[serde(rename = "obstacle blindé")]
    Blinde,
    /// Mur : coupe la ligne de tir.
    #[serde(rename = "obstacle plein")]
    Plein,
    /// Décombres, boue, eau basse : 2 cases par case.
    #[serde(rename = "terrain difficile")]
    Difficile,
}

impl Terrain {
    pub const TOUS: [Terrain; 4] = [Terrain::Bas, Terrain::Blinde, Terrain::Plein, Terrain::Difficile];

    pub fn valeur(self) -> &'static str {
        match self {
            Terrain::Bas => "obstacle bas",
            Terrain::Blinde => "obstacle blindé",
            Terrain::Plein => "obstacle plein",
            Terrain::Difficile => "terrain difficile",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|t| t.valeur() == valeur)
    }

    /// Vrai pour un obstacle (bas, blindé ou plein) : on ne met pas le pied sur sa case.
    pub fn obstacle(self) -> bool {
        self != Terrain::Difficile
    }

    /// L'abri qu'il donne sur une ligne de tir ; aucun pour un terrain difficile.
    pub fn abri(self) -> Option<Abri> {
        match self {
            Terrain::Bas => Some(Abri::Partiel),
            Terrain::Blinde => Some(Abri::Lourd),
            Terrain::Plein => Some(Abri::Coupe),
            Terrain::Difficile => None,
        }
    }
}

/// Ce que la ligne de tir rencontre, du moins au plus protecteur pour la cible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Abri {
    Aucun = 0,
    Partiel = 1,
    Lourd = 2,
    /// Pas de tir.
    Coupe = 3,
}

impl Abri {
    /// La valeur de la 0.3 (0 à 3).
    pub fn valeur(self) -> u8 {
        self as u8
    }
}

// --- La géométrie ------------------------------------------------------------------------------------------------

/// Les six cases voisines.
pub fn voisins(case: Case) -> [Case; 6] {
    VOISINS.map(|(dq, dr)| (case.0 + dq, case.1 + dr))
}

/// Le plus petit nombre de pas d'une case à l'autre, chaque pas allant à une case voisine.
pub fn distance(a: Case, b: Case) -> i32 {
    let (dq, dr) = (a.0 - b.0, a.1 - b.1);
    (dq.abs() + dr.abs() + (dq + dr).abs()).div_euclid(2)
}

/// La case à cette colonne et cette ligne de la carte (lignes impaires décalées d'une demi-case vers la droite).
pub fn case(colonne: i32, ligne: i32) -> Case {
    (colonne - (ligne - (ligne & 1)).div_euclid(2), ligne)
}

/// La colonne et la ligne de la carte d'une case.
pub fn colonne_ligne(c: Case) -> (i32, i32) {
    let (q, r) = c;
    (q + (r - (r & 1)).div_euclid(2), r)
}

/// La case qui contient le point (fq, fr), en coordonnées axiales réelles. `round` de Python arrondit au pair.
fn arrondir(fq: f64, fr: f64) -> Case {
    let fs = -fq - fr;
    let (mut q, mut r, s) = (fq.round_ties_even(), fr.round_ties_even(), fs.round_ties_even());
    let (eq, er, es) = ((q - fq).abs(), (r - fr).abs(), (s - fs).abs());
    if eq > er && eq > es {
        q = -r - s;
    } else if er > es {
        r = -q - s;
    }
    // Des entiers de la taille d'une carte : la conversion est exacte.
    (q as i32, r as i32)
}

/// Les cases que traverse la ligne droite entre les centres de a et b, pas à pas, a et b compris. À chaque pas, un
/// ensemble : une case, ou deux quand la ligne passe pile entre elles.
pub fn ligne(a: Case, b: Case) -> Vec<BTreeSet<Case>> {
    let n = distance(a, b);
    if n == 0 {
        return vec![BTreeSet::from([a])];
    }
    (0..=n)
        .map(|i| {
            let t = f64::from(i) / f64::from(n);
            let fq = f64::from(a.0) + f64::from(b.0 - a.0) * t;
            let fr = f64::from(a.1) + f64::from(b.1 - a.1) * t;
            BTreeSet::from([
                arrondir(fq + DECALAGE, fr + 2.0 * DECALAGE),
                arrondir(fq - DECALAGE, fr - 2.0 * DECALAGE),
            ])
        })
        .collect()
}

/// La portée d'une arme, en cases (REGLES.md 7.11).
pub fn portee_en_cases(portee: Portee) -> i32 {
    match portee {
        Portee::Contact => 1,
        Portee::Courte => 8,
        Portee::Moyenne => 20,
        Portee::Longue => 40,
    }
}

// --- La carte ----------------------------------------------------------------------------------------------------

/// Ce que la carte refuse ; le message est celui de la 0.3.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ErreurCarte {
    /// Le combattant n'a pas de case (`KeyError` dans la 0.3).
    #[error("{0} n'est pas sur la carte.")]
    Absent(String),
    #[error("La case ({colonne}, {ligne}) n'est pas praticable.")]
    Impraticable { colonne: i32, ligne: i32 },
    #[error("La case ({colonne}, {ligne}) est déjà prise.")]
    Prise { colonne: i32, ligne: i32 },
    #[error("La case ({colonne}, {ligne}) est hors d'atteinte en un déplacement.")]
    HorsDAtteinte { colonne: i32, ligne: i32 },
}

/// Une carte de combat : ses dimensions, ses obstacles et la position de chaque combattant.
///
/// Les fonctions `allies(a, b)` disent si deux combattants sont du même côté : on traverse un allié, jamais un
/// ennemi. Un combattant à terre ou hors de combat ne bloque pas le passage, mais on ne s'arrête pas sur sa case.
#[derive(Debug, Clone)]
pub struct Carte<K> {
    pub largeur: i32,
    pub hauteur: i32,
    pub terrain: IndexMap<Case, Terrain>,
    /// Le combattant → sa case, dans l'ordre où ils ont été posés.
    pub positions: IndexMap<K, Case>,
    /// Le gabarit dont elle vient (la carte de combat générée).
    pub lieu: String,
    /// Le côté (« joueurs », « ennemis ») → la colonne de son bord.
    pub bords: IndexMap<String, i32>,
}

impl<K> Carte<K> {
    /// Une carte de ces dimensions et de ce terrain, sans combattant, lieu ni bord.
    pub fn nouvelle(largeur: i32, hauteur: i32, terrain: IndexMap<Case, Terrain>) -> Self {
        Self {
            largeur,
            hauteur,
            terrain,
            positions: IndexMap::new(),
            lieu: String::new(),
            bords: IndexMap::new(),
        }
    }

    /// Toutes les cases de la carte, ligne par ligne, colonne par colonne.
    pub fn cases(&self) -> Vec<Case> {
        (0..self.hauteur)
            .flat_map(|rang| (0..self.largeur).map(move |colonne| case(colonne, rang)))
            .collect()
    }

    /// Les cases praticables au bord de la carte : par là, on la quitte (fuir).
    pub fn cases_du_bord(&self) -> Vec<Case> {
        self.cases()
            .into_iter()
            .filter(|&c| {
                let (colonne, rang) = colonne_ligne(c);
                self.praticable(c)
                    && (colonne == 0 || colonne == self.largeur - 1 || rang == 0 || rang == self.hauteur - 1)
            })
            .collect()
    }

    /// Les cases praticables où personne ne se tient.
    pub fn libres(&self) -> Vec<Case> {
        let prises: HashSet<Case> = self.positions.values().copied().collect();
        self.cases()
            .into_iter()
            .filter(|c| self.praticable(*c) && !prises.contains(c))
            .collect()
    }

    /// On peut aller de a à b à pied, sans compter les combattants (le terrain difficile ralentit, il ne bloque
    /// pas).
    pub fn relie(&self, a: Case, b: Case) -> bool {
        let mut vus = HashSet::from([a]);
        let mut pile = vec![a];
        while let Some(c) = pile.pop() {
            if c == b {
                return true;
            }
            for v in voisins(c) {
                if !vus.contains(&v) && self.praticable(v) {
                    vus.insert(v);
                    pile.push(v);
                }
            }
        }
        false
    }

    /// Vrai si la case est sur la carte.
    pub fn dans(&self, c: Case) -> bool {
        let (colonne, rang) = colonne_ligne(c);
        (0..self.largeur).contains(&colonne) && (0..self.hauteur).contains(&rang)
    }

    /// Une case où l'on peut mettre le pied (sans compter qui s'y trouve).
    pub fn praticable(&self, c: Case) -> bool {
        self.dans(c) && !self.terrain.get(&c).is_some_and(|t| t.obstacle())
    }

    /// Ce que coûte d'entrer dans la case : 2 en terrain difficile, 1 sinon.
    pub fn cout(&self, c: Case) -> i32 {
        if self.terrain.get(&c) == Some(&Terrain::Difficile) {
            2
        } else {
            1
        }
    }

    /// Les combattants sur cette case, dans l'ordre où ils ont été posés.
    pub fn occupants(&self, c: Case) -> Vec<&K> {
        self.positions
            .iter()
            .filter(|(_, p)| **p == c)
            .map(|(x, _)| x)
            .collect()
    }

    /// Ce que la ligne de tir rencontre entre deux cases (REGLES.md 7.11) : le plus protecteur des obstacles
    /// traversés ; entre deux cases, celle qui protège le plus. Un obstacle bas ou blindé collé au tireur (en a) ne
    /// compte pas (il tire par-dessus) ; un obstacle plein coupe toujours la ligne. Sert aussi à savoir ce que
    /// donnerait une position avant de s'y rendre.
    pub fn abri_entre(&self, a: Case, b: Case) -> Abri {
        let pas = ligne(a, b);
        let milieu = pas.get(1..pas.len().saturating_sub(1)).unwrap_or_default();
        let mut pire = Abri::Aucun;
        for c in milieu.iter().flatten() {
            let Some(abri) = self.terrain.get(c).and_then(|t| t.abri()) else {
                continue;
            };
            if abri != Abri::Coupe && distance(*c, a) == 1 {
                continue;
            }
            pire = pire.max(abri);
        }
        pire
    }
}

impl<K: Clone + Eq + Hash + fmt::Display> Carte<K> {
    /// La case du combattant.
    pub fn position(&self, combattant: &K) -> Result<Case, ErreurCarte> {
        self.positions
            .get(combattant)
            .copied()
            .ok_or_else(|| ErreurCarte::Absent(combattant.to_string()))
    }

    /// Pose un combattant sur une case libre et praticable (à l'ouverture, ou quand il rejoint le combat).
    pub fn placer(&mut self, combattant: &K, c: Case) -> Result<(), ErreurCarte> {
        let (colonne, ligne) = colonne_ligne(c);
        if !self.praticable(c) {
            return Err(ErreurCarte::Impraticable { colonne, ligne });
        }
        if self.occupants(c).into_iter().any(|x| x != combattant) {
            return Err(ErreurCarte::Prise { colonne, ligne });
        }
        self.positions.insert(combattant.clone(), c);
        Ok(())
    }

    /// Retire le combattant de la carte (rien s'il n'y était pas).
    pub fn retirer(&mut self, combattant: &K) {
        self.positions.shift_remove(combattant);
    }

    /// Les cases où il peut finir un déplacement, avec ce qu'elles coûtent (REGLES.md 7.11) : `pas` cases au plus,
    /// 2 par case de terrain difficile, sans traverser d'obstacle ni d'ennemi debout ; une case occupée se traverse
    /// (allié, ou combattant à terre) mais on ne s'y arrête pas. `debout(x)` : x bloque encore le passage.
    ///
    /// Les cases viennent dans l'ordre où le chemin le moins cher les a trouvées, comme dans la 0.3.
    pub fn atteignables(
        &self,
        combattant: &K,
        allies: impl Fn(&K, &K) -> bool,
        debout: impl Fn(&K) -> bool,
        pas: i32,
    ) -> Result<IndexMap<Case, i32>, ErreurCarte> {
        let depart = self.position(combattant)?;
        let mut couts: IndexMap<Case, i32> = IndexMap::from([(depart, 0)]);
        let mut file = BinaryHeap::from([Reverse((0, depart))]);
        while let Some(Reverse((cout, c))) = file.pop() {
            if couts.get(&c).is_some_and(|&connu| cout > connu) {
                continue;
            }
            for v in voisins(c) {
                if !self.praticable(v) {
                    continue;
                }
                let bloque = self
                    .occupants(v)
                    .into_iter()
                    .filter(|x| *x != combattant)
                    .any(|x| debout(x) && !allies(combattant, x));
                if bloque {
                    continue;
                }
                let total = cout + self.cout(v);
                if total <= pas && total < couts.get(&v).copied().unwrap_or(pas + 1) {
                    couts.insert(v, total);
                    file.push(Reverse((total, v)));
                }
            }
        }
        Ok(couts
            .into_iter()
            .filter(|(c, _)| *c != depart && self.occupants(*c).into_iter().all(|x| x == combattant))
            .collect())
    }

    /// Le déplace s'il peut atteindre cette case ; rend le nombre de cases parcourues (coût du terrain compris).
    pub fn deplacer(
        &mut self,
        combattant: &K,
        vers: Case,
        allies: impl Fn(&K, &K) -> bool,
        debout: impl Fn(&K) -> bool,
        pas: i32,
    ) -> Result<i32, ErreurCarte> {
        let possibles = self.atteignables(combattant, allies, debout, pas)?;
        let Some(&cout) = possibles.get(&vers) else {
            let (colonne, ligne) = colonne_ligne(vers);
            return Err(ErreurCarte::HorsDAtteinte { colonne, ligne });
        };
        self.positions.insert(combattant.clone(), vers);
        Ok(cout)
    }

    /// Le nombre de cases entre deux combattants.
    pub fn ecart(&self, a: &K, b: &K) -> Result<i32, ErreurCarte> {
        Ok(distance(self.position(a)?, self.position(b)?))
    }

    /// Ce que la ligne de tir rencontre entre le tireur et la cible (REGLES.md 7.11) : voir [`Carte::abri_entre`].
    pub fn abri(&self, tireur: &K, cible: &K) -> Result<Abri, ErreurCarte> {
        Ok(self.abri_entre(self.position(tireur)?, self.position(cible)?))
    }

    /// La case juste derrière la victime, à l'opposé de la source qui la touche au contact ; aucune si elles ne
    /// sont pas voisines.
    pub fn derriere(&self, source: &K, victime: &K) -> Result<Option<Case>, ErreurCarte> {
        let (s, v) = (self.position(source)?, self.position(victime)?);
        if distance(s, v) != 1 {
            return Ok(None);
        }
        Ok(Some((2 * v.0 - s.0, 2 * v.1 - s.1)))
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    /// Un combattant réduit à ce que la carte regarde : un nom et un côté.
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Pion {
        nom: &'static str,
        cote: &'static str,
    }

    impl fmt::Display for Pion {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.nom)
        }
    }

    fn pion(nom: &'static str) -> Pion {
        Pion { nom, cote: "joueurs" }
    }

    fn ennemi(nom: &'static str) -> Pion {
        Pion { nom, cote: "ennemis" }
    }

    fn allies(a: &Pion, b: &Pion) -> bool {
        a.cote == b.cote
    }

    fn debout(_: &Pion) -> bool {
        true
    }

    fn carte(largeur: i32, hauteur: i32, terrain: impl IntoIterator<Item = (Case, Terrain)>) -> Carte<Pion> {
        Carte::nouvelle(largeur, hauteur, terrain.into_iter().collect())
    }

    fn libre() -> Carte<Pion> {
        carte(30, 30, [])
    }

    fn sha256(texte: &str) -> String {
        Sha256::digest(texte.as_bytes())
            .iter()
            .map(|o| format!("{o:02x}"))
            .collect()
    }

    // --- La géométrie

    #[test]
    fn six_voisines_chacune_a_un_pas() {
        let c = case(5, 5);
        assert_eq!(voisins(c).into_iter().collect::<HashSet<_>>().len(), 6);
        assert!(voisins(c).into_iter().all(|v| distance(c, v) == 1));
    }

    #[test]
    fn la_distance_compte_les_pas() {
        for (a, b, attendu) in [
            ((0, 0), (0, 0), 0),
            ((0, 0), (3, 0), 3),
            ((0, 0), (2, -4), 4),
            ((1, 2), (-2, 5), 3),
            ((0, 0), (-3, 1), 3),
        ] {
            assert_eq!(distance(a, b), attendu, "{a:?} {b:?}");
            assert_eq!(distance(b, a), attendu, "{b:?} {a:?}");
        }
    }

    #[test]
    fn sur_une_meme_ligne_de_la_carte_la_distance_est_l_ecart_des_colonnes() {
        for rang in 0..4 {
            assert_eq!(distance(case(1, rang), case(9, rang)), 8);
        }
    }

    #[test]
    fn colonne_et_ligne_aller_retour() {
        for (colonne, rang) in [(0, 0), (3, 1), (7, 4), (12, 9)] {
            assert_eq!(colonne_ligne(case(colonne, rang)), (colonne, rang));
        }
    }

    #[test]
    fn la_ligne_va_d_une_case_a_l_autre_pas_a_pas() {
        let pas = ligne(case(0, 0), case(4, 0));
        let attendu: Vec<BTreeSet<Case>> = (0..5).map(|i| BTreeSet::from([case(i, 0)])).collect();
        assert_eq!(pas, attendu);
    }

    #[test]
    fn une_ligne_qui_passe_entre_deux_cases_donne_les_deux() {
        let pas = ligne((0, 0), (2, -4));
        assert_eq!(pas[1], BTreeSet::from([(0, -1), (1, -1)]));
        assert_eq!(pas[3], BTreeSet::from([(1, -3), (2, -3)]));
        assert_eq!(pas[2], BTreeSet::from([(1, -2)]));
    }

    #[test]
    fn les_portees_en_cases() {
        let portees = [Portee::Contact, Portee::Courte, Portee::Moyenne, Portee::Longue];
        assert_eq!(portees.map(portee_en_cases), [1, 8, 20, 40]);
    }

    /// Toutes les lignes de trois départs vers les cases à 9 pas au plus : les mêmes que la 0.3, pas pour pas
    /// (empreinte relevée avec le Python de la 0.3).
    #[test]
    fn les_lignes_sont_celles_de_python() {
        let mut morceaux = Vec::new();
        for a in [(0, 0), (3, -2), (-4, 7)] {
            for dq in -9..10 {
                for dr in -9..10 {
                    let b = (a.0 + dq, a.1 + dr);
                    if distance(a, b) > 9 {
                        continue;
                    }
                    let texte: Vec<String> = ligne(a, b)
                        .iter()
                        .map(|p| {
                            p.iter()
                                .map(|(q, r)| format!("{q},{r}"))
                                .collect::<Vec<_>>()
                                .join(";")
                        })
                        .collect();
                    morceaux.push(format!("{},{}>{},{}={}", a.0, a.1, b.0, b.1, texte.join("|")));
                }
            }
        }
        assert_eq!(morceaux.len(), 813);
        assert_eq!(
            sha256(&morceaux.join("\n")),
            "cf64bd0bbb8149c2552232c4680ce6d9f449e4a942013739e46b33f83aecaa6b"
        );
    }

    /// Une carte de 12 × 12 semée d'obstacles de toutes sortes.
    fn semee() -> Carte<Pion> {
        let mut terrain = Vec::new();
        for colonne in 0..12 {
            for rang in 0..12 {
                let t = match (colonne * 7 + rang * 13) % 11 {
                    0 => Terrain::Bas,
                    3 => Terrain::Blinde,
                    7 => Terrain::Plein,
                    5 => Terrain::Difficile,
                    _ => continue,
                };
                terrain.push((case(colonne, rang), t));
            }
        }
        carte(12, 12, terrain)
    }

    /// Le couvert entre toutes les paires de cases d'une carte semée d'obstacles : le même que la 0.3.
    #[test]
    fn le_couvert_est_celui_de_python() {
        let c = semee();
        let cases = c.cases();
        let texte: String = cases
            .iter()
            .flat_map(|&a| cases.iter().map(move |&b| (a, b)))
            .map(|(a, b)| c.abri_entre(a, b).valeur().to_string())
            .collect();
        assert_eq!(texte.len(), 20736);
        assert_eq!(
            sha256(&texte),
            "de22b493a3fae31d53b115b7bbd8a6919e2b1eae3eb82f556e993386c88419ca"
        );
    }

    /// Les cases atteignables, dans l'ordre exact de la 0.3, avec un allié, un ennemi debout et un ennemi à terre.
    #[test]
    fn les_cases_atteignables_viennent_dans_l_ordre_de_python() {
        let mut c = semee();
        let (k, m, g, h) = (pion("Kaito"), pion("Mira"), ennemi("Ganger"), ennemi("Hiro"));
        c.placer(&k, case(5, 5)).unwrap();
        c.placer(&m, case(6, 5)).unwrap();
        c.placer(&g, case(6, 6)).unwrap();
        c.placer(&h, case(5, 4)).unwrap();
        let debout = |x: &Pion| x.nom != "Hiro";
        let texte = |pas| {
            c.atteignables(&k, allies, debout, pas)
                .unwrap()
                .iter()
                .map(|((q, r), v)| format!("{q},{r}:{v}"))
                .collect::<Vec<_>>()
                .join(";")
        };
        assert_eq!(
            texte(3),
            "4,4:1;2,5:2;4,3:2;3,3:2;5,4:2;5,3:2;5,5:2;4,6:2;1,5:3;4,2:3;3,2:3;5,2:3;5,6:3;3,7:3;4,7:3;6,2:3;6,4:3"
        );
        assert_eq!(
            sha256(&texte(6)),
            "807be7a2a5d4a367ef3bf17066c1200dde6f70a330211822934f6897afeead2d"
        );
        assert_eq!(c.atteignables(&k, allies, debout, 6).unwrap().len(), 55);
        let bord: Vec<(i32, i32)> = c.cases_du_bord().into_iter().map(colonne_ligne).take(8).collect();
        assert_eq!(bord, (3..11).map(|colonne| (colonne, 0)).collect::<Vec<_>>());
        assert_eq!(c.cases_du_bord().len(), 32);
        assert_eq!(c.libres().len(), 100);
    }

    // --- La carte : placer

    #[test]
    fn on_ne_place_pas_sur_un_obstacle_ni_sur_une_case_prise_ni_hors_de_la_carte() {
        let (k, g) = (pion("Kaito"), ennemi("Ganger"));
        let mut c = carte(10, 10, [(case(2, 2), Terrain::Plein)]);
        c.placer(&k, case(1, 1)).unwrap();
        assert_eq!(
            c.placer(&g, case(2, 2)).unwrap_err().to_string(),
            "La case (2, 2) n'est pas praticable."
        );
        assert_eq!(
            c.placer(&g, case(1, 1)).unwrap_err().to_string(),
            "La case (1, 1) est déjà prise."
        );
        assert!(c.placer(&g, case(10, 0)).is_err());
        c.placer(&g, case(3, 3)).unwrap();
        assert_eq!(c.ecart(&k, &g).unwrap(), distance(case(1, 1), case(3, 3)));
        assert_eq!(
            c.position(&pion("Mira")).unwrap_err().to_string(),
            "Mira n'est pas sur la carte."
        );
    }

    // --- Les déplacements

    #[test]
    fn en_terrain_libre_un_deplacement_atteint_toutes_les_cases_a_six_pas() {
        let k = pion("Kaito");
        let mut c = libre();
        c.placer(&k, case(15, 15)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert_eq!(possibles.len(), 3 * 6 * 7); // les cases à 1 à 6 pas, sans celle du départ
        assert_eq!(possibles.values().max(), Some(&6));
    }

    #[test]
    fn le_bord_de_la_carte_arrete_le_deplacement() {
        let k = pion("Kaito");
        let mut c = carte(5, 5, []);
        c.placer(&k, case(0, 0)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert!(possibles.keys().all(|x| c.dans(*x)));
    }

    #[test]
    fn un_mur_oblige_a_faire_le_tour() {
        let k = pion("Kaito");
        let mur = (0..9).map(|rang| (case(6, rang), Terrain::Plein));
        let mut c = carte(20, 20, mur);
        c.placer(&k, case(5, 4)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert!(!possibles.contains_key(&case(7, 4))); // derrière le mur : bien plus de 6 pas par le bout
        assert!(possibles.contains_key(&case(4, 4)));
    }

    #[test]
    fn le_terrain_difficile_coute_deux_cases() {
        let k = pion("Kaito");
        let boue =
            (6..9).flat_map(|colonne| (0..20).map(move |rang| (case(colonne, rang), Terrain::Difficile)));
        let mut c = carte(20, 20, boue);
        c.placer(&k, case(5, 10)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert_eq!(possibles[&case(6, 10)], 2);
        assert_eq!(possibles[&case(8, 10)], 6);
        assert!(!possibles.contains_key(&case(9, 10)));
    }

    fn couloir() -> Carte<Pion> {
        let murs = (0..20).flat_map(|colonne| [3, 5].map(|rang| (case(colonne, rang), Terrain::Plein)));
        carte(20, 9, murs)
    }

    #[test]
    fn on_traverse_un_allie_sans_s_arreter_sur_sa_case() {
        let (k, m) = (pion("Kaito"), pion("Mira"));
        let mut c = couloir();
        c.placer(&k, case(2, 4)).unwrap();
        c.placer(&m, case(3, 4)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert!(!possibles.contains_key(&case(3, 4)) && possibles.contains_key(&case(4, 4)));
    }

    #[test]
    fn un_ennemi_debout_bloque_le_passage_mais_pas_un_ennemi_a_terre() {
        let (k, g) = (pion("Kaito"), ennemi("Ganger"));
        let mut c = couloir();
        c.placer(&k, case(2, 4)).unwrap();
        c.placer(&g, case(3, 4)).unwrap();
        let possibles = c.atteignables(&k, allies, debout, CASES_PAR_DEPLACEMENT).unwrap();
        assert!(!possibles.contains_key(&case(4, 4)));
        let a_terre = |x: &Pion| x.nom != "Ganger";
        let possibles = c
            .atteignables(&k, allies, a_terre, CASES_PAR_DEPLACEMENT)
            .unwrap();
        assert!(possibles.contains_key(&case(4, 4)) && !possibles.contains_key(&case(3, 4)));
    }

    #[test]
    fn deplacer_pose_le_pion_et_dit_ce_que_le_chemin_a_coute() {
        let k = pion("Kaito");
        let mut c = libre();
        c.placer(&k, case(5, 5)).unwrap();
        assert_eq!(
            c.deplacer(&k, case(9, 5), allies, debout, CASES_PAR_DEPLACEMENT),
            Ok(4)
        );
        assert_eq!(c.position(&k), Ok(case(9, 5)));
        assert_eq!(
            c.deplacer(&k, case(16, 5), allies, debout, CASES_PAR_DEPLACEMENT)
                .unwrap_err()
                .to_string(),
            "La case (16, 5) est hors d'atteinte en un déplacement."
        );
    }

    // --- La ligne de tir et le couvert

    fn tir(terrain: &[(Case, Terrain)]) -> Abri {
        let (k, g) = (pion("Kaito"), ennemi("Ganger"));
        let mut c = carte(30, 30, terrain.iter().copied());
        c.placer(&k, case(0, 0)).unwrap();
        c.placer(&g, case(6, 0)).unwrap();
        c.abri(&k, &g).unwrap()
    }

    #[test]
    fn sans_obstacle_pas_d_abri() {
        assert_eq!(tir(&[]), Abri::Aucun);
    }

    #[test]
    fn un_obstacle_sur_la_ligne_donne_son_abri() {
        for (terrain, abri) in [
            (Terrain::Bas, Abri::Partiel),
            (Terrain::Blinde, Abri::Lourd),
            (Terrain::Plein, Abri::Coupe),
            (Terrain::Difficile, Abri::Aucun),
        ] {
            assert_eq!(tir(&[(case(4, 0), terrain)]), abri, "{terrain:?}");
        }
    }

    #[test]
    fn le_plus_protecteur_des_obstacles_compte() {
        assert_eq!(
            tir(&[(case(2, 0), Terrain::Bas), (case(4, 0), Terrain::Blinde)]),
            Abri::Lourd
        );
    }

    #[test]
    fn un_obstacle_bas_ou_blinde_colle_au_tireur_ne_compte_pas_mais_un_mur_coupe() {
        assert_eq!(tir(&[(case(1, 0), Terrain::Bas)]), Abri::Aucun);
        assert_eq!(tir(&[(case(1, 0), Terrain::Blinde)]), Abri::Aucun);
        assert_eq!(tir(&[(case(1, 0), Terrain::Plein)]), Abri::Coupe);
    }

    #[test]
    fn un_obstacle_colle_a_la_cible_compte() {
        assert_eq!(tir(&[(case(5, 0), Terrain::Bas)]), Abri::Partiel);
    }

    #[test]
    fn un_obstacle_hors_de_la_ligne_ne_compte_pas() {
        assert_eq!(tir(&[(case(3, 3), Terrain::Plein)]), Abri::Aucun);
    }

    #[test]
    fn entre_deux_cases_celle_qui_protege_le_plus_compte() {
        for obstacle in [(1, -3), (2, -3)] {
            let (k, g) = (pion("Kaito"), ennemi("Ganger"));
            let mut c = carte(30, 30, [(obstacle, Terrain::Bas)]);
            c.positions = IndexMap::from([(k.clone(), (0, 0)), (g.clone(), (2, -4))]);
            assert_eq!(c.abri(&k, &g), Ok(Abri::Partiel), "{obstacle:?}");
        }
    }

    #[test]
    fn derriere_la_victime_a_l_oppose_de_celui_qui_frappe() {
        let (k, g) = (pion("Kaito"), ennemi("Ganger"));
        let mut c = libre();
        c.placer(&k, case(4, 4)).unwrap();
        c.placer(&g, case(5, 4)).unwrap();
        assert_eq!(c.derriere(&k, &g), Ok(Some(case(6, 4))));
        c.placer(&g, case(8, 4)).unwrap();
        assert_eq!(c.derriere(&k, &g), Ok(None));
    }

    // --- Les cases libres et ce qui est relié

    #[test]
    fn les_cases_libres_n_ont_ni_obstacle_ni_combattant() {
        let k = pion("Kaito");
        let mut c = carte(
            4,
            3,
            [(case(1, 1), Terrain::Bas), (case(2, 1), Terrain::Difficile)],
        );
        c.placer(&k, case(0, 0)).unwrap();
        assert_eq!(c.cases().len(), 12);
        let libres = c.libres();
        assert!(!libres.contains(&case(1, 1)) && !libres.contains(&case(0, 0)));
        assert!(libres.contains(&case(2, 1)) && libres.len() == 10);
    }

    #[test]
    fn un_mur_de_bord_a_bord_separe_la_carte() {
        let mur = (0..6).map(|rang| (case(5, rang), Terrain::Plein));
        let mut c = carte(10, 6, mur);
        assert!(!c.relie(case(1, 2), case(8, 2)));
        c.terrain.shift_remove(&case(5, 5));
        assert!(c.relie(case(1, 2), case(8, 2)));
    }

    #[test]
    fn les_terrains_gardent_leur_nom_de_la_0_3() {
        for t in Terrain::TOUS {
            assert_eq!(Terrain::depuis_valeur(t.valeur()), Some(t));
            assert_eq!(serde_json::to_value(t).unwrap(), t.valeur());
        }
        assert_eq!(Abri::Coupe.valeur(), 3);
    }
}
