//! Les poursuites (REGLES.md 12.3) : la distance en crans, les événements de la route, les zones.
//!
//! Chaque round, le moteur tire un événement dans la colonne de la zone, fait passer les obstacles, puis lance un
//! jet opposé de Pilotage entre le fuyard et chaque poursuivant. Le MJ raconte.
//!
//! La poursuite ne garde que les identifiants de ses participants : leurs pilotes et leurs véhicules restent à
//! celui qui les tient (la session), qui les prête à chaque round par le trait [`Equipages`]. Avec les mêmes dés, un
//! round tire exactement ce que tire le Python, dans le même ordre (événement, obstacles, raccourci, jets opposés,
//! accidents, changement de zone).

use std::collections::BTreeSet;

use indexmap::IndexMap;
use thiserror::Error;

use crate::des::Des;
use crate::resolution::{Degre, Difficulte, Resultat, tester};
use crate::soins::Soigneur;
use crate::vehicules::{
    Blesser, CAPRICIEUX, DRESSAGE, Engin, PILOTAGE, Pilote, RapportAccident, TOUT_TERRAIN, accident,
    valeur_pilotage,
};

pub const DISTANCES: [&str; 4] = ["au contact", "proche", "loin", "semé"];
pub const AU_CONTACT: i32 = 0;
pub const PROCHE: i32 = 1;
pub const LOIN: i32 = 2;
pub const SEME: i32 = 3;
pub const BONUS_PAR_CRAN: i32 = 10;
pub const BONUS_CHANCE: i32 = 10;
pub const BONUS_NITRO: i32 = 10;
pub const MALUS_SANS_TOUT_TERRAIN: i32 = -20;
/// Un tout-terrain ou un blindé qui rate le barrage force le passage, à ce prix (12.3).
pub const MALUS_BARRAGE_FORCE: i32 = -20;
/// Une poursuite qui dure change d'elle-même de zone.
pub const ROUNDS_PAR_ZONE: i64 = 4;
/// L'issue d'une poursuite où le fuyard s'échappe.
pub const ISSUE_SEME: &str = "semé";
/// L'issue d'une poursuite où le fuyard est rattrapé.
pub const ISSUE_RATTRAPE: &str = "rattrapé";

/// Un événement de la route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Evenement {
    Degagee,
    LigneDroite,
    Circulation,
    Obstacle,
    Virage,
    Accidente,
    Raccourci,
    Barrage,
    Chance,
}

impl Evenement {
    pub const TOUS: [Evenement; 9] = [
        Evenement::Degagee,
        Evenement::LigneDroite,
        Evenement::Circulation,
        Evenement::Obstacle,
        Evenement::Virage,
        Evenement::Accidente,
        Evenement::Raccourci,
        Evenement::Barrage,
        Evenement::Chance,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Evenement::Degagee => "voie dégagée",
            Evenement::LigneDroite => "ligne droite",
            Evenement::Circulation => "circulation dense",
            Evenement::Obstacle => "obstacle soudain",
            Evenement::Virage => "virage serré",
            Evenement::Accidente => "terrain accidenté",
            Evenement::Raccourci => "raccourci",
            Evenement::Barrage => "barrage",
            Evenement::Chance => "coup de chance",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|e| e.valeur() == valeur)
    }

    /// La difficulté du test qu'impose un obstacle ; aucune pour un événement qui n'en est pas un.
    pub fn obstacle(self) -> Option<Difficulte> {
        match self {
            Evenement::Obstacle => Some(Difficulte::Normale),
            Evenement::Virage | Evenement::Accidente | Evenement::Barrage => Some(Difficulte::Difficile),
            _ => None,
        }
    }
}

/// La table des événements (1d10), une colonne par zone.
pub const ZONES: [(&str, [Evenement; 10]); 6] = {
    use Evenement::{
        Accidente as A, Barrage as B, Chance as CH, Circulation as C, Degagee as D, LigneDroite as LD,
        Obstacle as O, Raccourci as R, Virage as V,
    };
    [
        ("Centre-ville", [D, LD, C, C, C, O, V, R, B, CH]),
        ("Banlieue", [D, D, LD, LD, C, O, V, R, B, CH]),
        ("Bas-quartiers", [D, C, O, O, V, R, R, B, B, CH]),
        ("Zone industrielle", [D, LD, LD, C, O, O, V, R, B, CH]),
        ("Autoroute", [D, D, LD, LD, LD, LD, C, O, B, CH]),
        ("Hors de la ville", [D, LD, LD, LD, A, A, A, O, R, CH]),
    ]
};

/// Les zones où l'on passe depuis chaque zone.
pub const VOISINES: [(&str, &[&str]); 6] = [
    ("Centre-ville", &["Banlieue", "Bas-quartiers", "Autoroute"]),
    ("Banlieue", &["Centre-ville", "Autoroute", "Hors de la ville"]),
    ("Bas-quartiers", &["Centre-ville", "Zone industrielle"]),
    ("Zone industrielle", &["Bas-quartiers", "Autoroute"]),
    (
        "Autoroute",
        &[
            "Centre-ville",
            "Banlieue",
            "Zone industrielle",
            "Hors de la ville",
        ],
    ),
    ("Hors de la ville", &["Banlieue", "Autoroute"]),
];

/// La colonne d'événements d'une zone.
pub fn colonne(zone: &str) -> Option<&'static [Evenement; 10]> {
    ZONES.iter().find(|(nom, _)| *nom == zone).map(|(_, c)| c)
}

/// Les zones voisines d'une zone.
pub fn voisines(zone: &str) -> Option<&'static [&'static str]> {
    VOISINES.iter().find(|(nom, _)| *nom == zone).map(|(_, v)| *v)
}

/// Ce que les règles de la poursuite ne permettent pas.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PoursuiteImpossible(pub String);

/// Ceux qui tiennent les pilotes et les véhicules d'une poursuite (la session) : pour chaque participant, celui qui
/// conduit (un combattant, avec son armure) et son véhicule ; sans véhicule, il court (l'Athlétisme, sans vitesse
/// ni maniabilité).
pub trait Equipages {
    type Pilote: Pilote + ?Sized;

    /// Le pilote et son véhicule ; `None` pour un identifiant inconnu.
    fn equipage(&mut self, identifiant: &str) -> Option<(&mut Self::Pilote, Option<&mut Engin>)>;
}

/// Le plus simple des équipages : chaque identifiant, avec son pilote et son véhicule.
impl<P: Pilote> Equipages for IndexMap<String, (P, Option<Engin>)> {
    type Pilote = P;

    fn equipage(&mut self, identifiant: &str) -> Option<(&mut P, Option<&mut Engin>)> {
        self.get_mut(identifiant)
            .map(|(pilote, engin)| (pilote, engin.as_mut()))
    }
}

/// Un obstacle passé (ou non) par un participant.
#[derive(Debug, Clone, PartialEq)]
pub struct Obstacle {
    pub qui: String,
    pub test: Resultat,
    pub effet: String,
}

/// Le jet opposé entre le fuyard et un poursuivant.
#[derive(Debug, Clone, PartialEq)]
pub struct Duel {
    pub poursuivant: String,
    pub fuyard_test: Option<Resultat>,
    pub poursuivant_test: Option<Resultat>,
    /// Le nom du gagnant, s'il y en a un.
    pub gagnant: Option<String>,
    pub crans: i32,
    pub distance: String,
    pub effets: Vec<String>,
}

impl Duel {
    fn nouveau(
        poursuivant: String,
        tests: (Option<Resultat>, Option<Resultat>),
        gagnant: Option<String>,
        crans: i32,
    ) -> Self {
        Self {
            poursuivant,
            fuyard_test: tests.0,
            poursuivant_test: tests.1,
            gagnant,
            crans,
            distance: String::new(),
            effets: Vec::new(),
        }
    }
}

/// Ce qu'a donné un round.
#[derive(Debug, Clone, PartialEq)]
pub struct RapportRound<B> {
    pub round: i64,
    pub zone: String,
    pub de: u32,
    pub evenement: Evenement,
    pub obstacles: Vec<Obstacle>,
    pub duels: Vec<Duel>,
    pub accidents: Vec<RapportAccident<B>>,
    pub nouvelle_zone: Option<String>,
    pub issue: Option<String>,
    pub effets: Vec<String>,
}

/// Ce que le MJ choisit pour un round.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptionsRound {
    /// Le terrain, la même pour tous.
    pub difficulte: Difficulte,
    /// Ceux qui allument leur nitro ce round.
    pub nitro: BTreeSet<String>,
    /// Le fuyard tente le raccourci s'il se présente.
    pub raccourci: bool,
    /// Où le fuyard entraîne la poursuite sur une réussite majeure (une zone voisine).
    pub vers_zone: Option<String>,
}

/// Ce que le round a besoin de savoir d'un participant, lu au moment de s'en servir.
struct Vue {
    nom: String,
    en_vehicule: bool,
    /// La vitesse du moment ; à pied, −1 : plus lent que tout véhicule.
    cran: i32,
    maniabilite: i32,
    tout_terrain: bool,
    /// Un véhicule tout-terrain ou blindé ne reste pas bloqué devant un barrage (12.3).
    force_les_barrages: bool,
    monture: bool,
    dressage: bool,
}

/// Une poursuite en cours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Poursuite {
    pub fuyard: String,
    pub poursuivants: Vec<String>,
    pub zone: String,
    pub distances: IndexMap<String, i32>,
    pub round: i64,
    pub rounds_dans_la_zone: i64,
    pub abandons: BTreeSet<String>,
    /// « semé » ou « rattrapé » quand elle est finie.
    pub issue: Option<String>,
    /// Ce que perd chacun de ceux qui courent, à chaque jet (la neige, dehors : 15.3).
    pub malus_a_pied: i32,
}

fn equipage<'e, E: Equipages>(
    equipages: &'e mut E,
    identifiant: &str,
) -> Result<(&'e mut E::Pilote, Option<&'e mut Engin>), PoursuiteImpossible> {
    equipages
        .equipage(identifiant)
        .ok_or_else(|| PoursuiteImpossible(format!("« {identifiant} » n'est pas dans la poursuite.")))
}

fn vue<E: Equipages>(equipages: &mut E, identifiant: &str) -> Result<Vue, PoursuiteImpossible> {
    let (pilote, engin) = equipage(equipages, identifiant)?;
    let engin = engin.as_deref();
    let a = |propriete: &str| engin.is_some_and(|e| e.modele.a_la_propriete(propriete));
    Ok(Vue {
        nom: pilote.nom().to_string(),
        en_vehicule: engin.is_some(),
        cran: engin.map_or(-1, Engin::cran),
        maniabilite: engin.map_or(0, Engin::maniabilite),
        tout_terrain: a(TOUT_TERRAIN),
        force_les_barrages: engin.is_some_and(|e| a(TOUT_TERRAIN) || e.modele.blinde()),
        monture: engin.is_some_and(|e| e.modele.monture),
        dressage: a(DRESSAGE),
    })
}

/// Un cran perdu : le fuyard laisse approcher tous les poursuivants, un poursuivant se laisse distancer.
fn perdre_un_cran(decalage: &mut IndexMap<String, i32>, fuyard: &str, qui: &str) {
    if qui == fuyard {
        decalage.values_mut().for_each(|d| *d -= 1);
    } else if let Some(d) = decalage.get_mut(qui) {
        *d += 1;
    }
}

fn accidente(accidentes: &mut Vec<String>, qui: &str) {
    if !accidentes.iter().any(|a| a == qui) {
        accidentes.push(qui.to_string());
    }
}

impl Poursuite {
    /// Une poursuite qui commence dans `zone`. Un poursuivant sans distance de départ commence « proche ».
    pub fn nouvelle<E: Equipages>(
        fuyard: &str,
        poursuivants: &[&str],
        zone: &str,
        mut distances: IndexMap<String, i32>,
        malus_a_pied: i32,
        equipages: &mut E,
    ) -> Result<Self, PoursuiteImpossible> {
        if colonne(zone).is_none() {
            let zones: Vec<&str> = ZONES.iter().map(|(nom, _)| *nom).collect();
            return Err(PoursuiteImpossible(format!(
                "Zone inconnue « {zone} ». Zones : {}.",
                zones.join(", ")
            )));
        }
        if poursuivants.is_empty() {
            return Err(PoursuiteImpossible(
                "Une poursuite demande au moins un poursuivant.".to_string(),
            ));
        }
        for identifiant in std::iter::once(&fuyard).chain(poursuivants) {
            let (_, engin) = equipage(equipages, identifiant)?;
            if let Some(engin) = engin {
                let etat = engin.etat();
                if etat == "épave" || etat == "mourante" {
                    return Err(PoursuiteImpossible(format!(
                        "{} ne peut plus avancer ({etat}).",
                        engin.nom()
                    )));
                }
            }
        }
        for p in poursuivants {
            distances.entry((*p).to_string()).or_insert(PROCHE);
        }
        Ok(Self {
            fuyard: fuyard.to_string(),
            poursuivants: poursuivants.iter().map(|p| (*p).to_string()).collect(),
            zone: zone.to_string(),
            distances,
            round: 0,
            rounds_dans_la_zone: 0,
            abandons: BTreeSet::new(),
            issue: None,
            malus_a_pied,
        })
    }

    fn distance_de(&self, poursuivant: &str) -> i32 {
        self.distances.get(poursuivant).copied().unwrap_or(PROCHE)
    }

    /// Les poursuivants encore en course : ni semés, ni abandonnés.
    pub fn actifs(&self) -> Vec<String> {
        self.poursuivants
            .iter()
            .filter(|p| self.distance_de(p) != SEME && !self.abandons.contains(*p))
            .cloned()
            .collect()
    }

    /// La distance d'un poursuivant, en toutes lettres.
    pub fn distance(&self, poursuivant: &str) -> Option<&'static str> {
        let cran = self.distances.get(poursuivant)?;
        DISTANCES.get(usize::try_from(*cran).ok()?).copied()
    }

    /// Un poursuivant renonce ; s'il était le dernier, le fuyard a semé tout le monde.
    pub fn abandonner(&mut self, identifiant: &str) -> Result<(), PoursuiteImpossible> {
        if !self.distances.contains_key(identifiant) {
            return Err(PoursuiteImpossible(format!(
                "« {identifiant} » ne poursuit personne."
            )));
        }
        self.abandons.insert(identifiant.to_string());
        if self.actifs().is_empty() {
            self.issue = Some(ISSUE_SEME.to_string());
        }
        Ok(())
    }

    /// Le malus du temps pour qui court (0 en véhicule ou en selle).
    fn a_pied(&self, vue: &Vue) -> i32 {
        if vue.en_vehicule { 0 } else { self.malus_a_pied }
    }

    /// Un test du participant, avec ce modificateur tout compris, coché pour sa progression.
    fn jet<E: Equipages>(
        des: &mut Des,
        equipages: &mut E,
        identifiant: &str,
        difficulte: Difficulte,
        modificateur: i32,
    ) -> Result<Resultat, PoursuiteImpossible> {
        let (pilote, engin) = equipage(equipages, identifiant)?;
        let engin = engin.as_deref();
        let test = tester(
            des,
            valeur_pilotage(&*pilote, engin, PILOTAGE),
            difficulte,
            true,
            modificateur,
        );
        pilote.cocher(if engin.is_some() { PILOTAGE } else { "Athlétisme" }, &test);
        Ok(test)
    }

    /// Un test du participant, avec le malus de ceux qui courent.
    fn tester<E: Equipages>(
        &self,
        des: &mut Des,
        equipages: &mut E,
        identifiant: &str,
        difficulte: Difficulte,
        modificateur: i32,
    ) -> Result<Resultat, PoursuiteImpossible> {
        let a_pied = self.a_pied(&vue(equipages, identifiant)?);
        Self::jet(des, equipages, identifiant, difficulte, modificateur + a_pied)
    }

    /// Le bonus de nitro, si le participant l'allume ce round (une fois par scène).
    fn nitro<E: Equipages>(
        equipages: &mut E,
        identifiant: &str,
        nitro: &BTreeSet<String>,
    ) -> Result<i32, PoursuiteImpossible> {
        if !nitro.contains(identifiant) {
            return Ok(0);
        }
        let (pilote, engin) = equipage(equipages, identifiant)?;
        match engin {
            Some(engin) if engin.modele.nitro() => {
                if engin.nitro_utilisee {
                    return Err(PoursuiteImpossible(format!(
                        "{} a déjà brûlé sa nitro dans cette scène.",
                        pilote.nom()
                    )));
                }
                engin.nitro_utilisee = true;
                Ok(BONUS_NITRO)
            }
            _ => Err(PoursuiteImpossible(format!("{} n'a pas de nitro.", pilote.nom()))),
        }
    }

    /// Un round : `blesser(des, victime, degats)` dit comment un accident blesse les occupants (sans lui, les dégâts
    /// sont seulement retirés des PV).
    ///
    /// Une erreur en cours de round (une nitro déjà brûlée) laisse la poursuite comme le Python la laisse : le round
    /// compté, les dés tirés.
    pub fn jouer_round<E: Equipages, B>(
        &mut self,
        des: &mut Des,
        equipages: &mut E,
        options: &OptionsRound,
        mut blesser: Option<&mut Blesser<'_, E::Pilote, B>>,
    ) -> Result<RapportRound<B>, PoursuiteImpossible> {
        if let Some(issue) = &self.issue {
            return Err(PoursuiteImpossible(format!("La poursuite est finie : {issue}.")));
        }
        let voisines_ici = voisines(&self.zone).unwrap_or(&[]);
        if let Some(vers) = &options.vers_zone
            && !voisines_ici.contains(&vers.as_str())
        {
            return Err(PoursuiteImpossible(format!(
                "Depuis {}, on rejoint seulement : {}.",
                self.zone,
                voisines_ici.join(", ")
            )));
        }
        self.round += 1;
        self.rounds_dans_la_zone += 1;
        let de = des.lancer(10);
        let evenement = colonne(&self.zone)
            .and_then(|c| c.get((de as usize).saturating_sub(1)))
            .copied()
            .unwrap_or(Evenement::Degagee);
        let mut r = RapportRound {
            round: self.round,
            zone: self.zone.clone(),
            de,
            evenement,
            obstacles: Vec::new(),
            duels: Vec::new(),
            accidents: Vec::new(),
            nouvelle_zone: None,
            issue: None,
            effets: Vec::new(),
        };
        let fuyard = self.fuyard.clone();
        let actifs = self.actifs();
        // + : la distance augmente
        let mut decalage: IndexMap<String, i32> = actifs.iter().map(|p| (p.clone(), 0)).collect();
        let (mut bloques, mut forcent) = (BTreeSet::new(), BTreeSet::new());
        let mut accidentes: Vec<String> = Vec::new();

        // Les obstacles de la route
        if let Some(difficulte) = evenement.obstacle() {
            for c in std::iter::once(&fuyard).chain(&actifs) {
                let v = vue(equipages, c)?;
                let malus = if evenement == Evenement::Accidente && v.en_vehicule && !v.tout_terrain {
                    MALUS_SANS_TOUT_TERRAIN
                } else {
                    0
                };
                let test = self.tester(des, equipages, c, difficulte, malus)?;
                let effet = if test.degre == Degre::Maladresse {
                    accidente(&mut accidentes, c);
                    "accident".to_string()
                } else if !test.reussi() {
                    if evenement == Evenement::Barrage && v.force_les_barrages {
                        forcent.insert(c.clone());
                        format!("force le passage : {MALUS_BARRAGE_FORCE} au jet opposé")
                    } else if evenement == Evenement::Barrage {
                        bloques.insert(c.clone());
                        "bloqué : il ne bouge pas ce round".to_string()
                    } else {
                        perdre_un_cran(&mut decalage, &fuyard, c);
                        "perd un cran".to_string()
                    }
                } else {
                    "passe".to_string()
                };
                r.obstacles.push(Obstacle {
                    qui: v.nom.clone(),
                    test,
                    effet,
                });
                if v.monture
                    && matches!(evenement, Evenement::Obstacle | Evenement::Barrage)
                    && test.degre != Degre::Maladresse
                {
                    let difficulte = if v.dressage {
                        Difficulte::Facile
                    } else {
                        Difficulte::Normale
                    };
                    let panique = self.tester(des, equipages, c, difficulte, 0)?;
                    if !panique.reussi() {
                        perdre_un_cran(&mut decalage, &fuyard, c);
                    }
                    r.obstacles.push(Obstacle {
                        qui: v.nom,
                        test: panique,
                        effet: if panique.reussi() {
                            "garde sa monture en main"
                        } else {
                            "la monture panique : perd un cran"
                        }
                        .to_string(),
                    });
                }
            }
        }

        // Le raccourci, que seul le fuyard peut tenter
        if evenement == Evenement::Raccourci && options.raccourci && !accidentes.contains(&fuyard) {
            let nom = vue(equipages, &fuyard)?.nom;
            let test = self.tester(des, equipages, &fuyard, Difficulte::Difficile, 0)?;
            if test.degre == Degre::Maladresse {
                accidente(&mut accidentes, &fuyard);
            }
            for d in decalage.values_mut() {
                *d += if test.reussi() { 1 } else { -1 };
            }
            r.obstacles.push(Obstacle {
                qui: nom,
                test,
                effet: if test.reussi() {
                    "raccourci : un cran de plus"
                } else {
                    "raccourci raté : un cran de moins"
                }
                .to_string(),
            });
        }

        // Les jets opposés, un par poursuivant
        let mut nitro_fuyard = Self::nitro(equipages, &fuyard, &options.nitro)?;
        let nom_fuyard = vue(equipages, &fuyard)?.nom;
        let vers_zone = options.vers_zone.as_deref().filter(|z| !z.is_empty());
        let mut zone_choisie: Option<String> = None;
        let mut paires: Vec<(usize, String)> = Vec::new();
        for p in &actifs {
            if accidentes.contains(&fuyard) {
                break;
            }
            if accidentes.contains(p) {
                continue;
            }
            let nitro_poursuivant = Self::nitro(equipages, p, &options.nitro)?;
            let mut duel = self.duel(
                des,
                equipages,
                p,
                (evenement, options.difficulte),
                (nitro_fuyard, nitro_poursuivant),
                (&bloques, &forcent),
            )?;
            nitro_fuyard = 0; // la nitro ne vaut que pour un seul jet
            if duel.fuyard_test.is_some_and(|t| t.degre == Degre::Maladresse) {
                accidente(&mut accidentes, &fuyard);
            }
            if duel
                .poursuivant_test
                .is_some_and(|t| t.degre == Degre::Maladresse)
            {
                accidente(&mut accidentes, p);
            }
            let ecart = if duel.gagnant.as_deref() == Some(nom_fuyard.as_str()) {
                if duel.crans == 2
                    && let Some(vers) = vers_zone
                    && zone_choisie.is_none()
                {
                    zone_choisie = Some(vers.to_string());
                    duel.crans = 1;
                    duel.effets.push(format!("entraîne la poursuite vers : {vers}"));
                }
                duel.crans
            } else if duel.gagnant.as_deref().is_some_and(|g| !g.is_empty()) {
                -duel.crans
            } else {
                0
            };
            if let Some(d) = decalage.get_mut(p) {
                *d += ecart;
            }
            paires.push((r.duels.len(), p.clone()));
            r.duels.push(duel);
        }

        for p in &actifs {
            let nouvelle = self.distance_de(p) + decalage.get(p).copied().unwrap_or(0);
            self.distances.insert(p.clone(), nouvelle.clamp(AU_CONTACT, SEME));
        }

        // Les accidents : l'accidenté a perdu
        for c in &accidentes {
            let (pilote, engin) = equipage(equipages, c)?;
            match engin {
                Some(engin) if engin.modele.defaut.as_deref() == Some(CAPRICIEUX) => {
                    r.effets
                        .push(format!("{} : le moteur de {} cale.", pilote.nom(), engin.nom()))
                }
                Some(engin) => r
                    .accidents
                    .push(accident(des, engin, &mut [pilote], blesser.as_deref_mut())),
                None => r.effets.push(format!("{} chute.", pilote.nom())),
            }
            if *c == fuyard {
                for p in &actifs {
                    self.distances.insert(p.clone(), AU_CONTACT);
                }
                self.issue = Some(ISSUE_RATTRAPE.to_string());
            } else {
                self.distances.insert(c.clone(), SEME);
            }
        }
        for (i, p) in &paires {
            let distance = self.distance(p).unwrap_or_default().to_string();
            if let Some(duel) = r.duels.get_mut(*i) {
                duel.distance = distance;
            }
        }

        // Changer de zone
        if let Some(zone) = zone_choisie {
            r.nouvelle_zone = Some(zone);
        } else if self.rounds_dans_la_zone >= ROUNDS_PAR_ZONE {
            let voisines_ici = voisines(&self.zone).unwrap_or(&[]);
            let tirage = des.lancer(voisines_ici.len() as u32);
            r.nouvelle_zone = voisines_ici
                .get((tirage as usize).saturating_sub(1))
                .map(|z| (*z).to_string());
        }
        if let Some(zone) = &r.nouvelle_zone {
            self.zone = zone.clone();
            self.rounds_dans_la_zone = 0;
        }
        if self.issue.is_none() && self.actifs().is_empty() {
            self.issue = Some(ISSUE_SEME.to_string());
        }
        r.issue = self.issue.clone();
        Ok(r)
    }

    /// Le jet opposé du fuyard et d'un poursuivant : `contexte` (l'événement, la difficulté), `nitros` (fuyard,
    /// poursuivant), `barrages` (les bloqués, ceux qui forcent le passage).
    fn duel<E: Equipages>(
        &self,
        des: &mut Des,
        equipages: &mut E,
        p: &str,
        (evenement, difficulte): (Evenement, Difficulte),
        (nitro_fuyard, nitro_poursuivant): (i32, i32),
        (bloques, forcent): (&BTreeSet<String>, &BTreeSet<String>),
    ) -> Result<Duel, PoursuiteImpossible> {
        let f = self.fuyard.as_str();
        let vf = vue(equipages, f)?;
        let vp = vue(equipages, p)?;
        let (bloque_f, bloque_p) = (bloques.contains(f), bloques.contains(p));
        if bloque_f && bloque_p {
            let mut duel = Duel::nouveau(vp.nom, (None, None), None, 0);
            duel.effets.push("les deux sont bloqués".to_string());
            return Ok(duel);
        }
        if bloque_f || bloque_p {
            let (gagnant, bloque) = if bloque_f {
                (vp.nom.clone(), vf.nom)
            } else {
                (vf.nom, vp.nom.clone())
            };
            let mut duel = Duel::nouveau(vp.nom, (None, None), Some(gagnant), 1);
            duel.effets.push(format!("{bloque} est bloqué"));
            return Ok(duel);
        }

        let mut mod_f = nitro_fuyard + self.a_pied(&vf);
        let mut mod_p = nitro_poursuivant + self.a_pied(&vp);
        if forcent.contains(f) {
            mod_f += MALUS_BARRAGE_FORCE;
        }
        if forcent.contains(p) {
            mod_p += MALUS_BARRAGE_FORCE;
        }
        // La vitesse : +10 par cran d'écart au plus rapide (doublé en ligne droite, annulé dans la circulation)
        let ecart = (vf.cran - vp.cran).abs()
            * BONUS_PAR_CRAN
            * match evenement {
                Evenement::LigneDroite => 2,
                Evenement::Circulation => 0,
                _ => 1,
            };
        if vf.cran > vp.cran {
            mod_f += ecart;
        } else if vp.cran > vf.cran {
            mod_p += ecart;
        }
        if evenement == Evenement::Circulation {
            // la maniabilité doublée
            mod_f += vf.maniabilite;
            mod_p += vp.maniabilite;
        }
        if evenement == Evenement::Chance {
            // pour celui qui est en train de perdre
            if self.distance_de(p) <= PROCHE {
                mod_f += BONUS_CHANCE;
            } else {
                mod_p += BONUS_CHANCE;
            }
        }
        let test_f = Self::jet(des, equipages, f, difficulte, mod_f)?;
        let test_p = Self::jet(des, equipages, p, difficulte, mod_p)?;
        let mut duel = Duel::nouveau(vp.nom.clone(), (Some(test_f), Some(test_p)), None, 0);
        if test_f.degre == Degre::Maladresse || test_p.degre == Degre::Maladresse {
            return Ok(duel);
        }
        if test_f.reussi() || test_p.reussi() {
            let degre_f = if test_f.reussi() {
                test_f.degre
            } else {
                Degre::Echec
            };
            let degre_p = if test_p.reussi() {
                test_p.degre
            } else {
                Degre::Echec
            };
            if degre_f != degre_p {
                let (gagnant, degre) = if degre_f > degre_p {
                    (vf.nom, degre_f)
                } else {
                    (vp.nom, degre_p)
                };
                duel.gagnant = Some(gagnant);
                duel.crans = if degre >= Degre::Majeure { 2 } else { 1 };
            }
        }
        Ok(duel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::FichePnj;
    use crate::equipement::Qualite;
    use crate::personnage::{CompetenceInconnue, Personnage, creer_personnage};
    use crate::progression::tests::netrunner;
    use crate::vehicules::Vehicule;
    use crate::vehicules::tests::{cheval, kit_nitro, moto, pilote, pneus, pnj, voiture};

    type Bord = IndexMap<String, (FichePnj, Option<Engin>)>;

    /// `poursuite()` des tests Python : deux pilotes (Pilotage 50), le fuyard et un flic.
    fn poursuite_entre(
        fuyard: Option<Vehicule>,
        poursuivant: Option<Vehicule>,
        zone: &str,
        malus_a_pied: i32,
    ) -> (Poursuite, Bord) {
        let mut bord: Bord = IndexMap::new();
        bord.insert("fuyard".into(), (pilote("Fuyard"), fuyard.map(Engin::nouveau)));
        bord.insert("flic".into(), (pilote("Flic"), poursuivant.map(Engin::nouveau)));
        let p = Poursuite::nouvelle(
            "fuyard",
            &["flic"],
            zone,
            IndexMap::new(),
            malus_a_pied,
            &mut bord,
        )
        .unwrap();
        (p, bord)
    }

    /// Le fuyard en voiture, le flic à moto, sur l'autoroute.
    fn poursuite() -> (Poursuite, Bord) {
        poursuite_entre(Some(voiture()), Some(moto()), "Autoroute", 0)
    }

    fn jouer(p: &mut Poursuite, bord: &mut Bord, des: &[u32], options: OptionsRound) -> RapportRound<()> {
        let mut des = Des::truques(des);
        let r = p.jouer_round::<_, ()>(&mut des, bord, &options, None).unwrap();
        assert_eq!(des.restantes(), 0, "des dés truqués n'ont pas servi");
        r
    }

    fn round(p: &mut Poursuite, bord: &mut Bord, des: &[u32]) -> RapportRound<()> {
        jouer(p, bord, des, OptionsRound::default())
    }

    fn erreur(p: &mut Poursuite, bord: &mut Bord, des: &[u32], options: OptionsRound) -> String {
        p.jouer_round::<_, ()>(&mut Des::truques(des), bord, &options, None)
            .unwrap_err()
            .0
    }

    fn nitro(qui: &str) -> OptionsRound {
        OptionsRound {
            nitro: [qui.to_string()].into(),
            ..OptionsRound::default()
        }
    }

    fn valeurs(duel: &Duel) -> (i32, i32) {
        (
            duel.fuyard_test.unwrap().valeur,
            duel.poursuivant_test.unwrap().valeur,
        )
    }

    #[test]
    fn les_zones_suivent_la_table() {
        assert!(!colonne("Autoroute").unwrap().contains(&Evenement::Virage));
        let hors = colonne("Hors de la ville").unwrap();
        assert_eq!(hors.iter().filter(|e| **e == Evenement::Accidente).count(), 3);
        assert!(
            !colonne("Bas-quartiers")
                .unwrap()
                .contains(&Evenement::LigneDroite)
        );
        for (zone, _) in ZONES {
            assert!(voisines(zone).unwrap().iter().all(|v| colonne(v).is_some()));
        }
        for e in Evenement::TOUS {
            assert_eq!(Evenement::depuis_valeur(e.valeur()), Some(e));
        }
    }

    #[test]
    fn le_fuyard_seme_sur_une_reussite_majeure() {
        let (mut p, mut bord) = poursuite();
        // Autoroute, 1 : voie dégagée. La moto est plus rapide d'un cran : +10. Fuyard 20 (majeure), flic 80 (raté).
        let r = round(&mut p, &mut bord, &[1, 20, 80]);
        let duel = &r.duels[0];
        assert_eq!(valeurs(duel), (50, 70));
        assert_eq!((duel.gagnant.as_deref(), duel.crans), (Some("Fuyard"), 2));
        assert!(p.distances["flic"] == SEME && r.issue.as_deref() == Some("semé"));
        assert!(erreur(&mut p, &mut bord, &[], OptionsRound::default()).contains("finie"));
    }

    #[test]
    fn le_fuyard_change_de_zone_au_lieu_du_deuxieme_cran() {
        let (mut p, mut bord) = poursuite();
        let vers = |zone: &str| OptionsRound {
            vers_zone: Some(zone.into()),
            ..OptionsRound::default()
        };
        let r = jouer(&mut p, &mut bord, &[1, 20, 80], vers("Banlieue"));
        assert!(p.distances["flic"] == LOIN && p.zone == "Banlieue");
        assert_eq!(r.nouvelle_zone.as_deref(), Some("Banlieue"));
        assert_eq!(
            erreur(&mut p, &mut bord, &[], vers("Bas-quartiers")),
            "Depuis Banlieue, on rejoint seulement : Centre-ville, Autoroute, Hors de la ville."
        );
    }

    #[test]
    fn circulation_et_ligne_droite() {
        let (mut p, mut bord) = poursuite();
        let r = round(&mut p, &mut bord, &[7, 90, 90]); // circulation : plus de vitesse, maniabilité doublée
        assert_eq!(r.evenement, Evenement::Circulation);
        assert_eq!(valeurs(&r.duels[0]), (50, 70));
        assert_eq!(p.distances["flic"], PROCHE);
        let r = round(&mut p, &mut bord, &[3, 90, 90]); // ligne droite : la vitesse compte double
        assert_eq!(r.duels[0].poursuivant_test.unwrap().valeur, 60 + 20);
    }

    #[test]
    fn obstacle_rate_un_cran_de_perdu() {
        let (mut p, mut bord) = poursuite();
        let r = round(&mut p, &mut bord, &[8, 90, 10, 90, 90]);
        let effets: Vec<&str> = r.obstacles.iter().map(|o| o.effet.as_str()).collect();
        assert_eq!(effets, ["perd un cran", "passe"]);
        assert_eq!(p.distances["flic"], AU_CONTACT);
    }

    #[test]
    fn barrage_le_bloque_perd_sans_jet() {
        let (mut p, mut bord) = poursuite();
        let r = round(&mut p, &mut bord, &[9, 90, 10]);
        assert_eq!(r.obstacles[0].test.valeur, 50 - 20); // difficile
        assert!(r.duels[0].fuyard_test.is_none() && r.duels[0].gagnant.as_deref() == Some("Flic"));
        assert_eq!(r.duels[0].effets, ["Fuyard est bloqué"]);
        assert_eq!(p.distances["flic"], AU_CONTACT);
    }

    #[test]
    fn barrage_un_tout_terrain_ou_un_blinde_force_le_passage() {
        let tout_terrain = Vehicule {
            modifications: vec![pneus()],
            ..voiture()
        };
        let blinde = Vehicule {
            blindage: 4,
            ..voiture()
        };
        for vehicule in [tout_terrain, blinde] {
            let (mut p, mut bord) = poursuite_entre(Some(vehicule), Some(moto()), "Autoroute", 0);
            // barrage : le fuyard rate son test, le flic passe
            let r = round(&mut p, &mut bord, &[9, 90, 10, 90, 90]);
            assert_eq!(r.obstacles[0].effet, "force le passage : -20 au jet opposé");
            let duel = &r.duels[0];
            assert_eq!(valeurs(duel), (50 - 20, 70)); // pas bloqué, mais −20
            assert!(duel.gagnant.is_none() && p.distances["flic"] == PROCHE);
        }
    }

    #[test]
    fn barrage_a_pied_on_reste_bloque() {
        let (mut p, mut bord) = poursuite_entre(None, Some(voiture()), "Autoroute", 0);
        let r = round(&mut p, &mut bord, &[9, 90, 10]);
        assert_eq!(r.obstacles[0].effet, "bloqué : il ne bouge pas ce round");
        assert!(r.duels[0].fuyard_test.is_none());
    }

    #[test]
    fn la_neige_gene_ceux_qui_courent() {
        let (mut p, mut bord) = poursuite_entre(None, Some(voiture()), "Autoroute", -10);
        let r = round(&mut p, &mut bord, &[8, 90, 90, 90, 90]); // obstacle soudain, puis le jet opposé
        assert_eq!(
            (r.obstacles[0].test.valeur, r.obstacles[1].test.valeur),
            (25 - 10, 50)
        );
        assert_eq!(valeurs(&r.duels[0]), (25 - 10, 50 + 30));
    }

    #[test]
    fn maladresse_l_accident_et_le_fuyard_est_rattrape() {
        let (mut p, mut bord) = poursuite();
        let r = round(&mut p, &mut bord, &[1, 100, 50, 1, 1, 1, 1, 1]);
        assert!(r.accidents[0].vehicule == "Voiture" && r.accidents[0].structure_perdue == 3);
        assert_eq!(bord["fuyard"].0.pv, 8);
        assert!(r.issue.as_deref() == Some("rattrapé") && p.distances["flic"] == AU_CONTACT);
    }

    #[test]
    fn un_vehicule_capricieux_cale() {
        let capricieuse = Vehicule {
            qualite: Qualite::Use,
            defaut: Some("capricieux".into()),
            ..voiture()
        };
        let (mut p, mut bord) = poursuite_entre(Some(capricieuse), Some(moto()), "Autoroute", 0);
        let r = round(&mut p, &mut bord, &[1, 100, 50]);
        assert!(r.accidents.is_empty() && r.effets[0].contains("cale"));
        assert_eq!(r.issue.as_deref(), Some("rattrapé"));
    }

    #[test]
    fn tous_les_quatre_rounds_la_zone_change() {
        let (mut p, mut bord) = poursuite();
        for _ in 0..3 {
            assert!(round(&mut p, &mut bord, &[1, 90, 90]).nouvelle_zone.is_none());
        }
        let r = round(&mut p, &mut bord, &[1, 90, 90, 2]);
        assert_eq!(r.nouvelle_zone.as_deref(), Some("Banlieue"));
        assert!(p.zone == "Banlieue" && p.rounds_dans_la_zone == 0);
    }

    #[test]
    fn la_nitro_une_fois_par_scene() {
        let moto_nitro = Vehicule {
            modifications: vec![kit_nitro()],
            ..moto()
        };
        let (mut p, mut bord) = poursuite_entre(Some(voiture()), Some(moto_nitro), "Autoroute", 0);
        let r = jouer(&mut p, &mut bord, &[1, 90, 90], nitro("flic"));
        assert_eq!(r.duels[0].poursuivant_test.unwrap().valeur, 80);
        assert!(erreur(&mut p, &mut bord, &[1], nitro("flic")).contains("déjà brûlé"));
        // Comme en Python, l'erreur tombe en cours de round : le round est compté.
        assert_eq!(p.round, 2);
        let (mut p, mut bord) = poursuite();
        assert_eq!(
            erreur(&mut p, &mut bord, &[1], nitro("fuyard")),
            "Fuyard n'a pas de nitro."
        );
    }

    #[test]
    fn a_pied_contre_une_voiture() {
        let (mut p, mut bord) = poursuite_entre(None, Some(voiture()), "Autoroute", 0);
        let r = round(&mut p, &mut bord, &[1, 90, 90]);
        assert_eq!(r.duels[0].fuyard_test.unwrap().valeur, 25); // l'Athlétisme du PNJ, sans rien
        assert_eq!(r.duels[0].poursuivant_test.unwrap().valeur, 50 + 30); // trois crans d'écart
    }

    #[test]
    fn la_monture_panique() {
        let (mut p, mut bord) = poursuite_entre(Some(cheval()), Some(moto()), "Autoroute", 0);
        let r = round(&mut p, &mut bord, &[8, 10, 90, 10, 90, 90]);
        let effets: Vec<&str> = r.obstacles.iter().map(|o| o.effet.as_str()).collect();
        assert_eq!(effets, ["passe", "la monture panique : perd un cran", "passe"]);
        assert_eq!(p.distances["flic"], AU_CONTACT);
    }

    #[test]
    fn raccourci_et_coup_de_chance() {
        let (mut p, mut bord) = poursuite_entre(Some(voiture()), Some(moto()), "Centre-ville", 0);
        let options = OptionsRound {
            raccourci: true,
            ..OptionsRound::default()
        };
        let r = jouer(&mut p, &mut bord, &[8, 10, 90, 90], options);
        assert_eq!(r.obstacles[0].effet, "raccourci : un cran de plus");
        assert_eq!(p.distances["flic"], LOIN);
        let r = round(&mut p, &mut bord, &[10, 90, 90]); // coup de chance : pour le flic, qui est en train de perdre
        assert_eq!(r.duels[0].poursuivant_test.unwrap().valeur, 70 + 10);
    }

    #[test]
    fn ce_que_la_poursuite_refuse() {
        let mut bord: Bord = IndexMap::new();
        bord.insert(
            "fuyard".into(),
            (pilote("Fuyard"), Some(Engin::nouveau(voiture()))),
        );
        bord.insert(
            "flic".into(),
            (pilote("Flic"), Some(Engin::avec_structure(voiture(), 0))),
        );
        let mut refus = |poursuivants: &[&str], zone: &str| {
            Poursuite::nouvelle("fuyard", poursuivants, zone, IndexMap::new(), 0, &mut bord)
                .unwrap_err()
                .0
        };
        assert_eq!(
            refus(&["flic"], "Lune"),
            "Zone inconnue « Lune ». Zones : Centre-ville, Banlieue, Bas-quartiers, Zone industrielle, Autoroute, \
             Hors de la ville."
        );
        assert_eq!(
            refus(&[], "Autoroute"),
            "Une poursuite demande au moins un poursuivant."
        );
        assert_eq!(
            refus(&["flic"], "Autoroute"),
            "Voiture ne peut plus avancer (épave)."
        );
    }

    #[test]
    fn abandonner_et_distances_de_depart() {
        let mut bord: Bord = IndexMap::new();
        for (id, nom) in [("fuyard", "Fuyard"), ("flic", "Flic"), ("garde", "Garde")] {
            bord.insert(id.into(), (pilote(nom), Some(Engin::nouveau(voiture()))));
        }
        let distances: IndexMap<String, i32> = [("garde".to_string(), LOIN)].into();
        let mut p =
            Poursuite::nouvelle("fuyard", &["flic", "garde"], "Autoroute", distances, 0, &mut bord).unwrap();
        assert_eq!(
            (p.distance("flic"), p.distance("garde")),
            (Some("proche"), Some("loin"))
        );
        assert_eq!(
            p.abandonner("passant").unwrap_err().0,
            "« passant » ne poursuit personne."
        );
        p.abandonner("flic").unwrap();
        assert!(p.issue.is_none() && p.actifs() == ["garde"]);
        p.abandonner("garde").unwrap();
        assert_eq!(p.issue.as_deref(), Some("semé"));
    }

    #[test]
    fn un_accident_de_poursuite_blesse_par_la_fonction_donnee() {
        let (mut p, mut bord) = poursuite();
        let mut blesses = Vec::new();
        let mut blesser = |_: &mut Des, victime: &mut FichePnj, degats: i32| {
            blesses.push((victime.nom.clone(), degats));
            victime.pv -= 2 * degats;
            "grave"
        };
        let mut des = Des::truques(&[1, 100, 50, 1, 1, 1, 1, 1]);
        let r = p
            .jouer_round(&mut des, &mut bord, &OptionsRound::default(), Some(&mut blesser))
            .unwrap();
        assert_eq!(r.accidents[0].occupants[0].blessure, Some("grave"));
        assert_eq!(blesses, [("Fuyard".to_string(), 2)]);
        assert_eq!(bord["fuyard"].0.pv, 6);
    }

    // --- Avec les dés au hasard : le même déroulé que le Python ---------------------------------------

    /// Un pilote de ces scénarios : Kaito (la fiche, qui coche) ou un PNJ.
    #[derive(Debug, Clone)]
    enum Qui {
        Kaito(Box<Personnage>),
        Pnj(Box<FichePnj>),
    }

    impl Soigneur for Qui {
        fn nom(&self) -> &str {
            match self {
                Qui::Kaito(k) => &k.nom,
                Qui::Pnj(p) => &p.nom,
            }
        }

        fn valeur(&self, competence: &str) -> Result<i32, CompetenceInconnue> {
            match self {
                Qui::Kaito(k) => Personnage::valeur(k, competence),
                Qui::Pnj(p) => Soigneur::valeur(p.as_ref(), competence),
            }
        }

        fn cocher(&mut self, competence: &str, resultat: &Resultat) {
            match self {
                Qui::Kaito(k) => Soigneur::cocher(k.as_mut(), competence, resultat),
                Qui::Pnj(p) => p.cocher(competence, resultat),
            }
        }
    }

    impl Pilote for Qui {
        fn protection(&self) -> i32 {
            match self {
                Qui::Kaito(k) => k.protection(),
                Qui::Pnj(p) => p.protection(),
            }
        }

        fn perdre_pv(&mut self, degats: i32) {
            match self {
                Qui::Kaito(k) => k.perdre_pv(degats),
                Qui::Pnj(p) => p.perdre_pv(degats),
            }
        }
    }

    type Equipage = IndexMap<String, (Qui, Option<Engin>)>;

    struct Scenario {
        bord: Equipage,
        zone: &'static str,
        distances: IndexMap<String, i32>,
        malus_a_pied: i32,
        options: fn(i64, &Poursuite) -> OptionsRound,
        abandons: &'static [(i64, &'static str)],
    }

    fn kaito() -> Qui {
        Qui::Kaito(Box::new(creer_personnage(&netrunner()).unwrap()))
    }

    fn un_pnj(nom: &str, competence: &str, valeur: i32) -> Qui {
        Qui::Pnj(Box::new(pnj(nom, &[(competence, valeur)])))
    }

    fn premiere_voisine(p: &Poursuite) -> Option<String> {
        voisines(&p.zone)
            .and_then(|v| v.first())
            .map(|z| (*z).to_string())
    }

    fn derniere_voisine(p: &Poursuite) -> Option<String> {
        voisines(&p.zone).and_then(|v| v.last()).map(|z| (*z).to_string())
    }

    fn nitro_au_round(n: i64, rounds: [i64; 2], qui: &str) -> BTreeSet<String> {
        if rounds.contains(&n) {
            [qui.to_string()].into()
        } else {
            BTreeSet::new()
        }
    }

    /// Les scénarios de `traces_poursuite.py`, à l'identique : le premier de l'équipage fuit.
    fn scenario(nom: &str) -> Scenario {
        let mut bord = Equipage::new();
        match nom {
            "moto" => {
                let moto_nitro = Vehicule {
                    qualite: Qualite::Personnalise,
                    modifications: vec![kit_nitro()],
                    ..moto()
                };
                let cheval_dresse = Vehicule {
                    proprietes: ["dressage de guerre".to_string()].into(),
                    ..cheval()
                };
                bord.insert("kaito".into(), (kaito(), Some(Engin::nouveau(moto_nitro))));
                bord.insert(
                    "flic".into(),
                    (un_pnj("Flic", "Pilotage", 50), Some(Engin::nouveau(voiture()))),
                );
                bord.insert(
                    "cavalier".into(),
                    (
                        un_pnj("Cavalier", "Pilotage", 40),
                        Some(Engin::nouveau(cheval_dresse)),
                    ),
                );
                Scenario {
                    bord,
                    zone: "Centre-ville",
                    distances: IndexMap::new(),
                    malus_a_pied: 0,
                    options: |n, p| OptionsRound {
                        nitro: nitro_au_round(n, [1, 3], "kaito"),
                        raccourci: true,
                        vers_zone: premiere_voisine(p),
                        ..OptionsRound::default()
                    },
                    abandons: &[],
                }
            }
            "a_pied" => {
                bord.insert("voleur".into(), (un_pnj("Voleur", "Athlétisme", 45), None));
                bord.insert("kaito".into(), (kaito(), None));
                bord.insert(
                    "garde".into(),
                    (un_pnj("Garde", "Pilotage", 35), Some(Engin::nouveau(cheval()))),
                );
                Scenario {
                    bord,
                    zone: "Hors de la ville",
                    distances: [("kaito".to_string(), AU_CONTACT)].into(),
                    malus_a_pied: -10,
                    options: |n, _| OptionsRound {
                        difficulte: if n % 2 == 0 {
                            Difficulte::Difficile
                        } else {
                            Difficulte::Normale
                        },
                        ..OptionsRound::default()
                    },
                    abandons: &[],
                }
            }
            _ => {
                let tout_terrain = Vehicule {
                    modifications: vec![pneus()],
                    ..voiture()
                };
                let pickup = Vehicule {
                    nom: "Pick-up".into(),
                    qualite: Qualite::Use,
                    defaut: Some("capricieux".into()),
                    blindage: 4,
                    ..voiture()
                };
                let moto_nitro = Vehicule {
                    modifications: vec![kit_nitro()],
                    ..moto()
                };
                bord.insert("kaito".into(), (kaito(), Some(Engin::nouveau(tout_terrain))));
                bord.insert(
                    "pickup".into(),
                    (un_pnj("Pickup", "Pilotage", 45), Some(Engin::nouveau(pickup))),
                );
                bord.insert(
                    "motard".into(),
                    (un_pnj("Motard", "Pilotage", 55), Some(Engin::nouveau(moto_nitro))),
                );
                Scenario {
                    bord,
                    zone: "Bas-quartiers",
                    distances: [("pickup".to_string(), LOIN)].into(),
                    malus_a_pied: 0,
                    options: |n, p| OptionsRound {
                        nitro: nitro_au_round(n, [2, 4], "motard"),
                        raccourci: n % 2 == 1,
                        vers_zone: if n % 2 == 1 { derniere_voisine(p) } else { None },
                        ..OptionsRound::default()
                    },
                    abandons: &[(5, "pickup")],
                }
            }
        }
    }

    fn res(test: Option<Resultat>) -> String {
        test.map_or("-".to_string(), |t| {
            format!("{}/{}/{}", t.jet, t.valeur, t.degre as i32)
        })
    }

    fn trace_round(r: &RapportRound<()>, p: &Poursuite) -> String {
        let mut morceaux = vec![format!(
            "r{} {} {} {}",
            r.round,
            r.zone,
            r.de,
            r.evenement.valeur()
        )];
        for o in &r.obstacles {
            morceaux.push(format!("O {} {} {}", o.qui, res(Some(o.test)), o.effet));
        }
        for d in &r.duels {
            let mut ligne = format!(
                "D {} {} {} {} {} {}",
                d.poursuivant,
                res(d.fuyard_test),
                res(d.poursuivant_test),
                d.gagnant.as_deref().unwrap_or("-"),
                d.crans,
                d.distance
            );
            if !d.effets.is_empty() {
                ligne += &format!(" [{}]", d.effets.join(", "));
            }
            morceaux.push(ligne);
        }
        for a in &r.accidents {
            let occupants: Vec<String> = a
                .occupants
                .iter()
                .map(|o| format!("{}:{}", o.qui, o.degats))
                .collect();
            morceaux.push(format!(
                "A {} {} {} {} {}",
                a.vehicule,
                a.vitesse,
                a.structure_perdue,
                a.etat,
                occupants.join(",")
            ));
        }
        morceaux.extend(r.effets.iter().map(|e| format!("E {e}")));
        if let Some(zone) = &r.nouvelle_zone {
            morceaux.push(format!("Z {zone}"));
        }
        let distances: Vec<String> = p
            .poursuivants
            .iter()
            .map(|id| format!("{id}:{}", p.distances[id]))
            .collect();
        morceaux.push(format!("= {}", distances.join(" ")));
        if let Some(issue) = &r.issue {
            morceaux.push(format!("I {issue}"));
        }
        morceaux.join("; ")
    }

    /// Joue le scénario avec `Des(graine)`, au plus 8 rounds, et rend son déroulé comme `traces_poursuite.py`.
    fn derouler(nom: &str, graine: i128) -> Vec<String> {
        let mut s = scenario(nom);
        let ids: Vec<String> = s.bord.keys().cloned().collect();
        let poursuivants: Vec<&str> = ids.iter().skip(1).map(String::as_str).collect();
        let mut p = Poursuite::nouvelle(
            &ids[0],
            &poursuivants,
            s.zone,
            s.distances,
            s.malus_a_pied,
            &mut s.bord,
        )
        .unwrap();
        let mut des = Des::avec_graine(graine);
        let mut lignes = Vec::new();
        for n in 1..=8 {
            if p.issue.is_some() {
                break;
            }
            if let Some((_, qui)) = s.abandons.iter().find(|(tour, _)| *tour == n) {
                p.abandonner(qui).unwrap();
                lignes.push(format!("ab {qui} {}", p.issue.as_deref().unwrap_or("-")));
                if p.issue.is_some() {
                    break;
                }
            }
            match p.jouer_round::<_, ()>(&mut des, &mut s.bord, &(s.options)(n, &p), None) {
                Ok(r) => lignes.push(trace_round(&r, &p)),
                Err(e) => lignes.push(format!("r! {} {e}", p.round)),
            }
        }
        let mut fin: Vec<String> = s
            .bord
            .iter()
            .map(|(id, (qui, engin))| {
                let pv = match qui {
                    Qui::Kaito(k) => k.pv,
                    Qui::Pnj(pnj) => pnj.pv,
                };
                match engin {
                    Some(e) => format!("{id}:{pv}:{}:{}", e.structure, i32::from(e.nitro_utilisee)),
                    None => format!("{id}:{pv}"),
                }
            })
            .collect();
        let Some((Qui::Kaito(kaito), _)) = s.bord.get("kaito") else {
            panic!("pas de Kaito dans le scénario {nom}");
        };
        let coches: Vec<&str> = kaito.competences_cochees.iter().map(String::as_str).collect();
        fin.push(format!("coches:{}", coches.join(",")));
        lignes.push(format!("fin {}", fin.join(" ")));
        lignes
    }

    #[test]
    fn avec_les_memes_des_le_meme_deroule_que_le_python() {
        let mut blocs = 0;
        for bloc in TRACES_PYTHON.split("# ").filter(|b| !b.trim().is_empty()) {
            let mut lignes = bloc.lines();
            let entete = lignes.next().unwrap();
            let (nom, graine) = entete.split_once(' ').unwrap();
            let attendu: Vec<&str> = lignes.filter(|l| !l.trim().is_empty()).collect();
            let obtenu = derouler(nom, graine.trim().parse().unwrap());
            assert_eq!(obtenu, attendu, "scénario {nom}, graine {graine}");
            blocs += 1;
        }
        assert_eq!(blocs, 12);
    }

    /// Relevé avec le vrai moteur Python de la 0.3 (`traces_poursuite.py`, les mêmes scénarios que [`scenario`],
    /// graines 1, 2, 3 et 2026) : chaque round (`r`), ses obstacles (`O` qui jet/valeur/degré effet), ses duels
    /// (`D` poursuivant fuyard poursuivant gagnant crans distance [effets]), ses accidents (`A`), ses effets (`E`),
    /// son changement de zone (`Z`), les distances (`=`) et l'issue (`I`) ; `r!` une erreur en cours de round, `ab`
    /// un abandon, `fin` les PV, la structure et la nitro de chacun, puis les compétences cochées de Kaito.
    const TRACES_PYTHON: &str = "
# moto 1
r1 Centre-ville 3 circulation dense; D Flic 73/70/1 98/50/1 - 0 proche; D Cavalier 9/60/5 33/60/3 Kaito 1 loin [entraîne la poursuite vers : Banlieue]; Z Banlieue; = flic:1 cavalier:2
r2 Banlieue 2 voie dégagée; D Flic 64/60/1 98/50/1 - 0 proche; D Cavalier 58/60/3 61/50/1 Kaito 1 semé; = flic:1 cavalier:3
r! 3 Kaito a déjà brûlé sa nitro dans cette scène.
r4 Banlieue 8 raccourci; O Kaito 4/30/5 raccourci : un cran de plus; D Flic 50/60/3 56/50/1 Kaito 1 semé; = flic:3 cavalier:3; I semé
fin kaito:8:15:1 flic:10:30:0 cavalier:10:15:0 coches:Pilotage
# moto 2
r1 Centre-ville 1 voie dégagée; D Flic 12/70/5 11/50/4 Kaito 1 loin [entraîne la poursuite vers : Banlieue]; D Cavalier 47/60/3 22/50/4 Cavalier 2 au contact; Z Banlieue; = flic:2 cavalier:0
r2 Banlieue 5 circulation dense; D Flic 33/60/3 78/50/1 Kaito 1 semé; D Cavalier 28/60/4 78/60/1 Kaito 1 proche [entraîne la poursuite vers : Centre-ville]; Z Centre-ville; = flic:3 cavalier:1
r! 3 Kaito a déjà brûlé sa nitro dans cette scène.
r4 Centre-ville 10 coup de chance; D Cavalier 88/70/1 21/50/4 Cavalier 2 au contact; = flic:3 cavalier:0
r5 Centre-ville 7 virage serré; O Kaito 82/30/1 perd un cran; O Cavalier 51/30/1 perd un cran; D Cavalier 93/60/1 66/50/1 - 0 au contact; = flic:3 cavalier:0
r6 Centre-ville 6 obstacle soudain; O Kaito 70/50/1 perd un cran; O Cavalier 57/50/1 perd un cran; O Cavalier 65/70/3 garde sa monture en main; D Cavalier 35/60/3 5/50/5 Cavalier 2 au contact; Z Banlieue; = flic:3 cavalier:0
r7 Banlieue 6 obstacle soudain; O Kaito 60/50/1 perd un cran; O Cavalier 41/50/3 passe; O Cavalier 49/70/3 garde sa monture en main; D Cavalier 55/60/3 68/50/1 Kaito 1 au contact; = flic:3 cavalier:0
r8 Banlieue 3 ligne droite; D Cavalier 72/70/1 23/50/4 Cavalier 2 au contact; = flic:3 cavalier:0
fin kaito:8:15:1 flic:10:30:0 cavalier:10:15:0 coches:Pilotage
# moto 3
r1 Centre-ville 4 circulation dense; D Flic 76/70/1 70/50/1 - 0 proche; D Cavalier 17/60/4 48/60/3 Kaito 1 loin [entraîne la poursuite vers : Banlieue]; Z Banlieue; = flic:1 cavalier:2
r2 Banlieue 10 coup de chance; D Flic 61/70/3 81/50/1 Kaito 1 loin; D Cavalier 75/60/1 9/60/5 Cavalier 2 au contact; = flic:2 cavalier:0
r! 3 Kaito a déjà brûlé sa nitro dans cette scène.
r4 Banlieue 1 voie dégagée; D Flic 61/60/1 34/50/3 Flic 1 proche; D Cavalier 71/60/1 30/50/3 Cavalier 1 au contact; = flic:1 cavalier:0
r5 Banlieue 4 ligne droite; D Flic 92/70/1 61/50/1 - 0 proche; D Cavalier 70/70/3 71/50/1 Kaito 1 proche; Z Autoroute; = flic:1 cavalier:1
r6 Autoroute 7 circulation dense; D Flic 82/60/1 20/50/4 Flic 2 au contact; D Cavalier 30/60/4 82/60/1 Kaito 1 loin [entraîne la poursuite vers : Centre-ville]; Z Centre-ville; = flic:0 cavalier:2
r7 Centre-ville 3 circulation dense; D Flic 67/60/1 50/50/3 Flic 1 au contact; D Cavalier 95/60/1 2/60/5 Cavalier 2 au contact; = flic:0 cavalier:0
r8 Centre-ville 2 ligne droite; D Flic 21/70/4 98/50/1 Kaito 1 proche [entraîne la poursuite vers : Banlieue]; D Cavalier 76/70/1 6/50/5 Cavalier 2 au contact; Z Banlieue; = flic:1 cavalier:0
fin kaito:8:15:1 flic:10:30:0 cavalier:10:15:0 coches:Pilotage
# moto 2026
r1 Centre-ville 2 ligne droite; D Flic 41/80/3 65/50/1 Kaito 1 loin; D Cavalier 66/70/3 83/50/1 Kaito 1 loin; = flic:2 cavalier:2
r2 Centre-ville 2 ligne droite; D Flic 29/70/4 77/50/1 Kaito 1 semé [entraîne la poursuite vers : Banlieue]; D Cavalier 80/70/1 72/50/1 - 0 loin; Z Banlieue; = flic:3 cavalier:2
r! 3 Kaito a déjà brûlé sa nitro dans cette scène.
r4 Banlieue 8 raccourci; O Kaito 97/30/0 raccourci raté : un cran de moins; A Moto très rapide 12 endommagé Kaito:10; = flic:3 cavalier:0; I rattrapé
fin kaito:0:3:1 flic:10:30:0 cavalier:10:15:0 coches:Pilotage
# a_pied 1
r1 Hors de la ville 3 ligne droite; D Kaito 73/35/1 98/25/0 - 0 semé; D Garde 9/35/4 33/105/4 - 0 proche; E Kaito chute.; = kaito:3 garde:1
r2 Hors de la ville 2 ligne droite; D Garde 64/15/1 98/85/1 - 0 proche; = kaito:3 garde:1
r3 Hors de la ville 8 obstacle soudain; O Voleur 61/35/1 perd un cran; O Garde 84/45/1 perd un cran; O Garde 49/45/1 la monture panique : perd un cran; D Garde 27/35/3 13/75/5 Garde 2 au contact; = kaito:3 garde:0
r4 Hors de la ville 8 obstacle soudain; O Voleur 4/35/5 passe; O Garde 50/45/1 perd un cran; O Garde 56/45/1 la monture panique : perd un cran; D Garde 78/15/1 98/55/1 - 0 loin; Z Banlieue; = kaito:3 garde:2
r5 Banlieue 8 raccourci; D Garde 35/35/3 93/75/1 Voleur 1 semé; = kaito:3 garde:3; I semé
fin voleur:10 kaito:8 garde:10:15:0 coches:
# a_pied 2
r1 Hors de la ville 1 voie dégagée; D Kaito 12/35/4 11/25/4 - 0 au contact; D Garde 47/35/1 22/75/4 Garde 2 au contact; = kaito:0 garde:0
r2 Hors de la ville 5 terrain accidenté; O Voleur 33/15/1 perd un cran; O Kaito 78/5/1 perd un cran; O Garde 28/5/1 perd un cran; D Kaito 78/15/1 5/5/3 Kaito 1 au contact; D Garde 75/15/1 88/55/1 - 0 au contact; = kaito:0 garde:0
r3 Hors de la ville 3 ligne droite; D Kaito 56/35/1 82/25/1 - 0 au contact; D Garde 51/35/1 93/105/3 Garde 1 au contact; = kaito:0 garde:0
r4 Hors de la ville 9 raccourci; D Kaito 48/15/1 70/5/1 - 0 au contact; D Garde 57/15/1 65/55/1 - 0 au contact; Z Autoroute; = kaito:0 garde:0
r5 Autoroute 1 voie dégagée; D Kaito 4/35/5 47/25/1 Voleur 2 loin; D Garde 60/35/1 41/75/3 Garde 1 au contact; = kaito:2 garde:0
r6 Autoroute 7 circulation dense; D Kaito 55/15/1 68/5/1 - 0 loin; D Garde 22/15/1 72/35/1 - 0 au contact; = kaito:2 garde:0
r7 Autoroute 3 ligne droite; D Kaito 31/35/3 30/25/1 Voleur 1 semé; D Garde 4/35/5 23/105/4 Voleur 2 loin; = kaito:3 garde:2
r8 Autoroute 6 ligne droite; D Garde 23/15/1 18/85/4 Garde 2 au contact; Z Zone industrielle; = kaito:3 garde:0
fin voleur:10 kaito:8 garde:10:15:0 coches:Athlétisme
# a_pied 3
r1 Hors de la ville 4 ligne droite; D Kaito 76/35/1 70/25/1 - 0 au contact; D Garde 17/35/4 48/105/4 - 0 proche; = kaito:0 garde:1
r2 Hors de la ville 10 coup de chance; D Kaito 61/25/1 81/5/1 - 0 au contact; D Garde 75/25/1 9/55/5 Garde 2 au contact; = kaito:0 garde:0
r3 Hors de la ville 10 coup de chance; D Kaito 2/45/5 61/25/1 Voleur 2 loin; D Garde 34/45/3 71/75/3 - 0 au contact; = kaito:2 garde:0
r4 Hors de la ville 4 ligne droite; D Kaito 25/15/1 92/5/1 - 0 loin; D Garde 61/15/1 70/85/3 Garde 1 au contact; Z Autoroute; = kaito:2 garde:0
r5 Autoroute 7 circulation dense; D Kaito 82/35/1 20/25/3 Kaito 1 proche; D Garde 30/35/3 82/55/1 Voleur 1 proche; = kaito:1 garde:1
r6 Autoroute 3 ligne droite; D Kaito 67/15/1 50/5/1 - 0 proche; D Garde 95/15/1 2/85/5 Garde 2 au contact; = kaito:1 garde:0
r7 Autoroute 2 voie dégagée; D Kaito 21/35/3 98/25/0 - 0 semé; D Garde 76/35/1 6/75/5 Garde 2 au contact; E Kaito chute.; = kaito:3 garde:0
r8 Autoroute 5 ligne droite; D Garde 100/15/0 4/85/5 - 0 au contact; E Voleur chute.; Z Zone industrielle; = kaito:3 garde:0; I rattrapé
fin voleur:10 kaito:8 garde:10:15:0 coches:Athlétisme
# a_pied 2026
r1 Hors de la ville 2 ligne droite; D Kaito 41/35/1 65/25/1 - 0 au contact; D Garde 66/35/1 83/105/3 Garde 1 au contact; = kaito:0 garde:0
r2 Hors de la ville 2 ligne droite; D Kaito 29/15/1 77/5/1 - 0 au contact; D Garde 80/15/1 72/85/3 Garde 1 au contact; = kaito:0 garde:0
r3 Hors de la ville 7 terrain accidenté; O Voleur 74/15/1 perd un cran; O Kaito 71/5/1 perd un cran; O Garde 94/5/1 perd un cran; D Kaito 100/35/0 99/25/0 - 0 semé; E Voleur chute.; E Kaito chute.; = kaito:3 garde:0; I rattrapé
fin voleur:10 kaito:8 garde:10:15:0 coches:
# barrages 1
r1 Bas-quartiers 3 obstacle soudain; O Kaito 73/40/1 perd un cran; O Pickup 98/45/0 accident; O Motard 9/65/5 passe; D Motard 33/40/3 16/75/4 Motard 2 au contact; E Pickup : le moteur de Pick-up cale.; = pickup:3 motard:0
r2 Bas-quartiers 8 barrage; O Kaito 98/20/0 accident; O Motard 58/45/1 bloqué : il ne bouge pas ce round; A Voiture rapide 14 intact Kaito:3; = pickup:3 motard:0; I rattrapé
fin kaito:5:16:0 pickup:10:30:0 motard:10:15:0 coches:Pilotage
# barrages 2
r1 Bas-quartiers 1 voie dégagée; D Pickup 12/40/4 11/45/4 - 0 loin; D Motard 47/40/1 22/75/4 Motard 2 au contact; = pickup:2 motard:0
r2 Bas-quartiers 5 virage serré; O Kaito 33/20/1 perd un cran; O Pickup 78/25/1 perd un cran; O Motard 28/45/3 passe; D Pickup 78/40/1 5/45/5 Pickup 2 au contact; D Motard 75/40/1 88/85/1 - 0 au contact; = pickup:0 motard:0
r3 Bas-quartiers 3 obstacle soudain; O Kaito 56/40/1 perd un cran; O Pickup 82/45/1 perd un cran; O Motard 51/65/3 passe; D Pickup 93/40/1 66/45/1 - 0 au contact; D Motard 48/40/1 70/75/3 Motard 1 au contact; = pickup:0 motard:0
r! 4 Motard a déjà brûlé sa nitro dans cette scène.
ab pickup -
r5 Bas-quartiers 8 barrage; O Kaito 41/20/1 force le passage : -20 au jet opposé; O Motard 49/45/1 bloqué : il ne bouge pas ce round; D Motard - - Kaito 1 proche [Motard est bloqué]; Z Zone industrielle; = pickup:0 motard:1
r6 Zone industrielle 9 barrage; O Kaito 22/20/1 force le passage : -20 au jet opposé; O Motard 72/45/1 bloqué : il ne bouge pas ce round; D Motard - - Kaito 1 loin [Motard est bloqué]; = pickup:0 motard:2
r7 Zone industrielle 3 ligne droite; D Motard 31/40/3 30/85/4 Motard 2 au contact; = pickup:0 motard:0
r8 Zone industrielle 1 voie dégagée; D Motard 23/40/3 42/75/3 - 0 au contact; = pickup:0 motard:0
fin kaito:8:30:0 pickup:10:30:0 motard:10:15:1 coches:Pilotage
# barrages 3
r1 Bas-quartiers 4 obstacle soudain; O Kaito 76/40/1 perd un cran; O Pickup 70/45/1 perd un cran; O Motard 17/65/4 passe; D Pickup 48/40/1 78/45/1 - 0 loin; D Motard 61/40/1 81/75/1 - 0 au contact; = pickup:2 motard:0
r2 Bas-quartiers 10 coup de chance; D Pickup 9/40/4 78/55/1 Kaito 2 semé; D Motard 2/50/5 61/85/3 Kaito 2 loin; = pickup:3 motard:2
r3 Bas-quartiers 5 virage serré; O Kaito 71/20/1 perd un cran; O Motard 30/45/3 passe; D Motard 25/40/3 92/75/1 Kaito 1 loin; = pickup:3 motard:2
r! 4 Motard a déjà brûlé sa nitro dans cette scène.
ab pickup -
r5 Bas-quartiers 8 barrage; O Kaito 51/20/1 force le passage : -20 au jet opposé; O Motard 82/45/1 bloqué : il ne bouge pas ce round; D Motard - - Kaito 1 semé [Motard est bloqué]; Z Centre-ville; = pickup:3 motard:3; I semé
fin kaito:8:30:0 pickup:10:30:0 motard:10:15:1 coches:Pilotage
# barrages 2026
r1 Bas-quartiers 2 circulation dense; D Pickup 41/40/1 65/45/1 - 0 loin; D Motard 66/40/1 83/75/1 - 0 proche; = pickup:2 motard:1
r2 Bas-quartiers 2 circulation dense; D Pickup 29/40/3 77/45/1 Kaito 1 semé; D Motard 80/40/1 72/85/3 Motard 1 au contact; = pickup:3 motard:0
r3 Bas-quartiers 7 raccourci; O Kaito 74/20/1 raccourci raté : un cran de moins; D Motard 71/40/1 94/75/1 - 0 au contact; = pickup:3 motard:0
r4 Bas-quartiers 8 barrage; O Kaito 97/20/0 accident; O Motard 99/45/0 accident; A Voiture rapide 11 intact Kaito:6; A Moto très rapide 6 intact Motard:15; Z Zone industrielle; = pickup:3 motard:3; I rattrapé
fin kaito:2:19:0 pickup:10:30:0 motard:0:9:1 coches:Pilotage
";
}
