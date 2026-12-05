//! Les dés du moteur : le d100 et les formules de dégâts (« 2d6+2 », « 1d8+1d4 »…).
//!
//! Tous les tirages passent par un objet [`Des`]. En jeu, il tire au hasard (un [`Hasard`] compatible avec Python).
//! Dans les tests et au banc, des dés truqués renvoient des valeurs imposées à l'avance, pour vérifier qu'un résultat
//! donné produit bien l'effet prévu par les règles.

use std::collections::VecDeque;
use std::fmt;

use thiserror::Error;

use crate::hasard::Hasard;

/// Une formule de dés mal écrite.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Formule de dés invalide : « {0} »")]
pub struct FormuleInvalide(pub String);

/// Un morceau de formule : des dés (« 2d6 ») ou une constante (« 2 »).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terme {
    /// +1 ou −1.
    pub signe: i32,
    /// Le nombre de dés, ou la valeur de la constante.
    pub nombre: u32,
    /// 0 pour une constante.
    pub faces: u32,
}

impl Terme {
    fn extreme(&self, minimum: bool) -> i64 {
        let nombre = i64::from(self.nombre);
        if self.faces == 0 {
            return i64::from(self.signe) * nombre;
        }
        // Un terme soustrait atteint son minimum quand ses dés font leur maximum, et inversement.
        let petit = if self.signe > 0 { minimum } else { !minimum };
        let valeur = if petit {
            nombre
        } else {
            nombre * i64::from(self.faces)
        };
        i64::from(self.signe) * valeur
    }
}

/// Une formule de dés, par exemple « 2d6+2 » ou « 1d8+1d4 ».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formule {
    pub termes: Vec<Terme>,
    pub texte: String,
}

impl Formule {
    /// Lit un texte comme « 2d6+2 ». Les espaces et la casse sont ignorés.
    pub fn lire(texte: &str) -> Result<Self, FormuleInvalide> {
        let propre: String = texte
            .chars()
            .filter(|c| *c != ' ')
            .flat_map(char::to_lowercase)
            .collect();
        let invalide = || FormuleInvalide(texte.to_string());
        let mut termes = Vec::new();
        let mut reste = propre.as_str();
        let mut premier = true;
        while !reste.is_empty() || premier {
            let mut signe = 1;
            if let Some(suite) = reste.strip_prefix('+') {
                reste = suite;
            } else if let Some(suite) = reste.strip_prefix('-') {
                signe = -1;
                reste = suite;
            } else if !premier {
                return Err(invalide());
            }
            premier = false;
            let fin = reste.find(['+', '-']).unwrap_or(reste.len());
            let (morceau, suite) = reste.split_at(fin);
            reste = suite;
            termes.push(lire_terme(morceau, signe).ok_or_else(invalide)?);
            if reste.is_empty() {
                break;
            }
        }
        Ok(Self {
            termes,
            texte: propre,
        })
    }

    /// Le plus petit résultat possible.
    pub fn minimum(&self) -> i64 {
        self.termes.iter().map(|t| t.extreme(true)).sum()
    }

    /// Le plus grand résultat possible (utile pour les critiques).
    pub fn maximum(&self) -> i64 {
        self.termes.iter().map(|t| t.extreme(false)).sum()
    }
}

impl fmt::Display for Formule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.texte)
    }
}

fn chiffres(texte: &str) -> Option<u32> {
    if texte.is_empty() || !texte.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    texte.parse().ok()
}

/// Un terme « NdF », « dF » ou « N ».
fn lire_terme(morceau: &str, signe: i32) -> Option<Terme> {
    match morceau.split_once('d') {
        Some((nombre, faces)) => {
            let nombre = if nombre.is_empty() { 1 } else { chiffres(nombre)? };
            let faces = chiffres(faces)?;
            (nombre >= 1 && faces >= 2).then_some(Terme { signe, nombre, faces })
        }
        None => Some(Terme {
            signe,
            nombre: chiffres(morceau)?,
            faces: 0,
        }),
    }
}

#[derive(Debug, Clone)]
enum Source {
    Hasard(Hasard),
    Truques {
        valeurs: VecDeque<u32>,
        /// Les dés qui prennent le relais si un test lance plus de dés que prévu (hors des tests du moteur).
        secours: Hasard,
        anomalies: Vec<String>,
    },
}

/// Les dés du jeu.
#[derive(Debug, Clone)]
pub struct Des {
    source: Source,
}

impl Default for Des {
    fn default() -> Self {
        Self::nouveaux()
    }
}

impl Des {
    /// Des dés tirés au hasard, différents à chaque partie.
    pub fn nouveaux() -> Self {
        Self {
            source: Source::Hasard(Hasard::du_systeme()),
        }
    }

    /// Des dés reproductibles : avec la même graine, les mêmes tirages que `Des(graine)` du moteur Python.
    pub fn avec_graine(graine: i128) -> Self {
        Self {
            source: Source::Hasard(Hasard::avec_graine(graine)),
        }
    }

    /// Des dés truqués : chaque lancer renvoie la valeur suivante de la liste.
    pub fn truques(valeurs: &[u32]) -> Self {
        Self {
            source: Source::Truques {
                valeurs: valeurs.iter().copied().collect(),
                secours: Hasard::avec_graine(0),
                anomalies: Vec::new(),
            },
        }
    }

    /// Lance un dé à `faces` faces : un résultat de 1 à `faces`.
    pub fn lancer(&mut self, faces: u32) -> u32 {
        let faces = faces.max(1);
        match &mut self.source {
            // Le tirage est entre 1 et faces, qui tient dans un u32.
            Source::Hasard(h) => h.entier(1, i64::from(faces)) as u32,
            Source::Truques {
                valeurs,
                secours,
                anomalies,
            } => {
                let probleme = match valeurs.pop_front() {
                    Some(v) if (1..=faces).contains(&v) => return v,
                    Some(v) => format!("Valeur truquée {v} impossible sur un dé à {faces} faces."),
                    None => "Plus de valeurs truquées : le test a lancé plus de dés que prévu.".to_string(),
                };
                // Dans les tests du moteur, c'est une erreur du test : on l'arrête là.
                #[cfg(test)]
                {
                    let _ = (secours, anomalies); // inutiles ici : le test s'arrête
                    panic!("{probleme}");
                }
                #[cfg(not(test))]
                {
                    anomalies.push(probleme);
                    secours.entier(1, i64::from(faces)) as u32
                }
            }
        }
    }

    /// Un d100.
    pub fn d100(&mut self) -> u32 {
        self.lancer(100)
    }

    /// Lance une formule complète, par exemple « 2d6+2 ».
    pub fn jet(&mut self, formule: &Formule) -> i64 {
        let mut total = 0i64;
        for terme in &formule.termes {
            if terme.faces == 0 {
                total += i64::from(terme.signe) * i64::from(terme.nombre);
            } else {
                let somme: i64 = (0..terme.nombre)
                    .map(|_| i64::from(self.lancer(terme.faces)))
                    .sum();
                total += i64::from(terme.signe) * somme;
            }
        }
        total
    }

    /// Lit puis lance une formule écrite en texte.
    pub fn jet_texte(&mut self, formule: &str) -> Result<i64, FormuleInvalide> {
        Ok(self.jet(&Formule::lire(formule)?))
    }

    /// Le nombre de valeurs truquées pas encore utilisées (0 pour des dés au hasard).
    pub fn restantes(&self) -> usize {
        match &self.source {
            Source::Hasard(_) => 0,
            Source::Truques { valeurs, .. } => valeurs.len(),
        }
    }

    /// Ce qui a manqué aux dés truqués (lancer en trop, valeur impossible) ; vide pour des dés au hasard.
    pub fn anomalies(&self) -> &[String] {
        match &self.source {
            Source::Hasard(_) => &[],
            Source::Truques { anomalies, .. } => anomalies,
        }
    }

    /// Le générateur des dés au hasard, pour les tirages qui ne sont pas des dés (choisir dans une liste).
    pub fn hasard(&mut self) -> Option<&mut Hasard> {
        match &mut self.source {
            Source::Hasard(h) => Some(h),
            Source::Truques { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_et_maximum_des_formules() {
        for (texte, minimum, maximum) in [
            ("1d10", 1, 10),
            ("d6", 1, 6),
            ("2d6+2", 4, 14),
            ("1d8+1d4", 2, 12),
            ("1d3-1", 0, 2),
            ("3d6", 3, 18),
            (" 2D6 + 2 ", 4, 14),
            ("5", 5, 5),
            ("1d6-1d4", -3, 5),
        ] {
            let formule = Formule::lire(texte).unwrap();
            assert_eq!(
                (formule.minimum(), formule.maximum()),
                (minimum, maximum),
                "{texte}"
            );
        }
    }

    #[test]
    fn les_formules_mal_ecrites_sont_refusees() {
        for texte in [
            "",
            "d",
            "2d",
            "1d1",
            "0d6",
            "2d6+",
            "deux d six",
            "1d6*2",
            "+",
            "1d6++2",
        ] {
            assert!(Formule::lire(texte).is_err(), "{texte}");
        }
    }

    #[test]
    fn une_formule_peut_commencer_par_un_signe() {
        assert_eq!(Formule::lire("-1d4+5").unwrap().maximum(), 4);
        assert_eq!(Formule::lire("+2").unwrap().minimum(), 2);
    }

    #[test]
    fn jet_avec_des_truques() {
        let mut des = Des::truques(&[3, 5]);
        assert_eq!(des.jet_texte("2d6+2").unwrap(), 10);
        assert_eq!(des.restantes(), 0);
    }

    #[test]
    fn jet_avec_terme_soustrait() {
        assert_eq!(Des::truques(&[6, 4]).jet_texte("1d8-1d4").unwrap(), 2);
    }

    #[test]
    #[should_panic(expected = "impossible")]
    fn les_des_truques_refusent_une_valeur_impossible() {
        Des::truques(&[7]).lancer(6);
    }

    #[test]
    #[should_panic(expected = "Plus de valeurs truquées")]
    fn les_des_truques_signalent_un_lancer_en_trop() {
        let mut des = Des::truques(&[4]);
        des.lancer(6);
        des.lancer(6);
    }

    #[test]
    fn les_des_aleatoires_restent_dans_les_bornes() {
        let mut des = Des::avec_graine(42);
        let formule = Formule::lire("2d6+2").unwrap();
        for _ in 0..1000 {
            assert!((1..=100).contains(&des.d100()));
            assert!((4..=14).contains(&des.jet(&formule)));
        }
    }

    #[test]
    fn meme_graine_memes_tirages_que_python() {
        // random.Random(7) : [Des(graine=7).d100() for _ in range(5)] en Python.
        let mut des = Des::avec_graine(7);
        let tirages: Vec<u32> = (0..5).map(|_| des.d100()).collect();
        let mut autre = Des::avec_graine(7);
        let encore: Vec<u32> = (0..5).map(|_| autre.d100()).collect();
        assert_eq!(tirages, encore);
        assert_eq!(tirages, [42, 20, 51, 84, 7]);
    }
}
