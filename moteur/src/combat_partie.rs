//! Un combat à pied dans la partie : le code le mène, le MJ le raconte (REGLES.md 7.8).
//!
//! Le MJ parle à l'ouverture (`debut_combat`, inchangé), juste avant chaque menu du joueur (ce qui s'est passé
//! depuis son dernier tour, sans outils), puis à la fin (le récit, puis `fin_combat`). Quand le joueur choisit
//! « Parler » ou « Autre action », ou fuit, la main revient au MJ pour cette action seulement, avec des outils sans
//! attaque ni dégâts. Si un appel au MJ échoue, le combat continue avec les seules lignes du moteur.
//!
//! Porté de `aria/combat_partie.py` (0.3). Dans la 0.3, la session et la boucle du combat partageaient le même
//! combat ; ici, la boucle ([`CombatAuto`]) le possède le temps que le code mène : [`CombatDePartie`] le prend à la
//! session à l'ouverture, le lui rend chaque fois que la main passe au MJ (il peut y jouer un jet, y faire entrer
//! quelqu'un, ou le fermer avec `fin_combat`), puis le reprend s'il continue. Pendant le récit d'un round, le MJ
//! voit une copie du combat en cours : il ne fait que raconter.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::combat::{Combat, Decor, OptionsCombat};
use crate::combat_auto::{CombatAuto, Fin, Planificateur, cote};
use crate::combat_joueur::{
    ArretDuCombat, Ecran, Nature, Recit as RecitDuCombat, Retour, SessionDuCombat, Sortie, etat_visible,
    lignes_de_fin, mener_le_combat, ouvrir_le_combat,
};
use crate::combat_plan::PlanificateurLLM;
use crate::console::{Console, Interrompu};
use crate::des::Des;
use crate::equipement::Arme;
use crate::grille::distance;
use crate::inventaire::Famille;
use crate::llm::ErreurLLM;
use crate::magie::Sort;
use crate::outils::{JOUEUR, OUTILS_A_PIED, Session};
use crate::table::{Table, Tour};
use crate::temps::Moment;

/// Quand le MJ raconte (le réglage « Récit en combat »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Recit {
    /// Avant chaque menu du joueur : le défaut.
    #[default]
    ParRound,
    /// Une seule fois, à la fin du combat.
    ALaFin,
    /// Jamais : le code écrit lui-même les moments forts.
    Aucun,
}

impl Recit {
    pub const TOUS: [Recit; 3] = [Recit::ParRound, Recit::ALaFin, Recit::Aucun];

    pub fn valeur(self) -> &'static str {
        match self {
            Recit::ParRound => "round",
            Recit::ALaFin => "fin",
            Recit::Aucun => "aucun",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUS.into_iter().find(|r| r.valeur() == valeur)
    }
}

/// Les réglages de combat du joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReglagesDeCombat {
    pub recit: Recit,
    /// Voir les PV exacts des ennemis, au lieu de leur état.
    pub pv_exacts: bool,
    /// « Je choisis ma défense ».
    pub choisir_sa_defense: bool,
    /// Le LLM planifie le round des PNJ (étage 2) : éteint par défaut.
    pub pnj_par_le_llm: bool,
}

impl ReglagesDeCombat {
    /// Tolérant : une valeur inconnue ou mal typée prend sa valeur par défaut.
    pub fn depuis_json(brut: &Value) -> Self {
        let Some(brut) = brut.as_object() else {
            return Self::default();
        };
        let oui = |cle: &str| brut.get(cle) == Some(&Value::Bool(true));
        Self {
            recit: brut
                .get("recit")
                .and_then(Value::as_str)
                .and_then(Recit::depuis_valeur)
                .unwrap_or_default(),
            pv_exacts: oui("pv_exacts"),
            choisir_sa_defense: oui("choisir_sa_defense"),
            pnj_par_le_llm: oui("pnj_par_le_llm"),
        }
    }

    /// Les réglages en JSON, comme la page les écrit.
    pub fn vers_json(&self) -> Value {
        json!({"recit": self.recit.valeur(), "pv_exacts": self.pv_exacts,
               "choisir_sa_defense": self.choisir_sa_defense, "pnj_par_le_llm": self.pnj_par_le_llm})
    }
}

pub const MESSAGE_RECIT: &str = "[Combat : récit] Voici ce qui s'est passé, dans l'ordre. Ces faits sont exacts : ne change rien, n'ajoute rien.
{faits}
États : {etats}.
{positions}Décor : {decor}.
Raconte-le en trois à cinq phrases, dans l'ordre. Aucun chiffre : ni PV, ni dégâts, ni jets, ni cases. Une distance se dit comme dans « Positions maintenant », jamais autrement ; une blessure n'est jamais plus grave que l'état qu'en donne la ligne États. N'invente aucun ennemi, aucune arme, aucun effet. Ne décide rien à la place du joueur. N'appelle aucun outil et ne lui demande pas ce qu'il fait : son menu s'affiche après ton récit.";

pub const MESSAGE_FIN: &str = "[Combat : fin] {issue}
Faits depuis le dernier récit :
{faits}
États : {etats}.
Raconte la fin du combat en trois à cinq phrases, d'après ces faits seulement et sans chiffre. {suite}
Puis appelle `fin_combat` avec les moments forts du combat, en trois phrases au plus.";

pub const MESSAGE_ACTION: &str = "[Combat : action du joueur] Faits depuis le dernier récit :
{faits}
Pendant son tour, le joueur fait : « {texte} ». Le moteur a déjà déduit {cout}. Joue-le : un jet de base si l'issue est incertaine, sans attaque ni dégâts de son fait. Raconte en quelques phrases, puis rends-lui la main. N'appelle `fin_combat` que si le combat s'arrête vraiment (reddition, accord, ennemis qui partent).";

pub const MESSAGE_FUITE: &str = "[Combat : fuite] Faits depuis le dernier récit :
{faits}
Le joueur fuit à pied (deux déplacements dépensés). Ceux qui le poursuivent : {poursuivants}. Raconte son départ en deux ou trois phrases. Puis appelle `fin_combat` (moments forts en trois phrases au plus), puis `debut_poursuite` avec le fuyard « joueur », ces poursuivants (leurs identifiants : {identifiants}) et une zone qui convient au lieu.";

/// L'issue d'un combat fini, et ce que le MJ doit en raconter.
pub fn issue(fin: Fin) -> (&'static str, &'static str) {
    match fin {
        Fin::Victoire => ("Les ennemis ne tiennent plus : tombés, rendus ou partis.", ""),
        Fin::Defaite => (
            "Le joueur est hors de combat : le moteur a fixé son état (voir États).",
            "Ne dis pas qu'il meurt si son état ne le dit pas. Raconte ce que font ensuite les ennemis, sans nouveau \
             coup.",
        ),
        Fin::Essouffle => (
            "Plus personne n'arrive à finir l'autre.",
            "Les combattants se séparent.",
        ),
        Fin::EnCours => ("", ""),
    }
}

/// Ce que coûte au joueur l'action qu'il rend au MJ.
pub fn cout(nature: Nature) -> &'static str {
    match nature {
        Nature::Parler => "son action mineure",
        Nature::AutreAction => "son action simple",
        Nature::FinDuTour | Nature::Fuite => "",
    }
}

pub const AUCUN_FAIT: &str = "(rien de nouveau)";

/// Remplit un gabarit (`str.format` de Python) : chaque `{nom}` est remplacé par sa valeur, en un seul passage.
pub fn remplir(gabarit: &str, valeurs: &[(&str, &str)]) -> String {
    let mut texte = String::with_capacity(gabarit.len());
    let mut reste = gabarit;
    while let Some(debut) = reste.find('{') {
        texte.push_str(&reste[..debut]);
        let apres = &reste[debut + 1..];
        let remplace = apres.find('}').and_then(|fin| {
            let nom = &apres[..fin];
            valeurs
                .iter()
                .find(|(cle, _)| *cle == nom)
                .map(|(_, v)| (*v, fin))
        });
        match remplace {
            Some((valeur, fin)) => {
                texte.push_str(valeur);
                reste = &apres[fin + 1..];
            }
            None => {
                texte.push('{');
                reste = apres;
            }
        }
    }
    texte.push_str(reste);
    texte
}

/// Un tour du MJ à jouer, sur la table.
pub type JouerTour<'j, 'a> = dyn FnMut(&mut Table<'a>) -> Result<Tour, ErreurLLM> + 'j;

/// `raconter(table, jouer_tour)` : le jeu joue un tour du MJ (avec ses outils), en montre les lignes et la
/// narration ; une panne du serveur ne l'arrête pas.
pub type Raconter<'r, 'a> = dyn FnMut(&mut Table<'a>, &mut JouerTour<'_, 'a>) -> Result<(), Interrompu> + 'r;

// --- Ce que le menu du joueur demande à la session ---------------------------------------------------------------

/// Ce que la session sait du joueur pour son menu, relevé chaque fois que le code reprend la main : la boucle
/// possède alors le combat, et le menu ne change rien à la session.
struct VueDuJoueur {
    joueur: usize,
    magie: bool,
    sorts: Vec<Sort>,
    armes: Vec<Arme>,
    rangees: BTreeSet<String>,
    moment: Moment,
    genre: String,
}

impl VueDuJoueur {
    fn de(session: &Session, joueur: usize) -> Self {
        let armes = session.armes_du_joueur().unwrap_or_default();
        let rangees = if session.a_un_inventaire() {
            armes
                .iter()
                .filter(|a| {
                    session
                        .avec_inventaire(|inv| {
                            Ok(inv.a(&a.nom, Some(Famille::Arme)) && !inv.est_pret(&a.nom).unwrap_or(true))
                        })
                        .unwrap_or(false)
                })
                .map(|a| a.nom.clone())
                .collect()
        } else {
            BTreeSet::new()
        };
        Self {
            joueur,
            magie: session.a_la_magie(),
            sorts: session
                .sorts_connus(JOUEUR)
                .map(|s| s.into_values().collect())
                .unwrap_or_default(),
            armes,
            rangees,
            moment: session.moment,
            genre: session.univers.genre.clone(),
        }
    }
}

impl SessionDuCombat for VueDuJoueur {
    fn joueur(&self) -> usize {
        self.joueur
    }

    fn a_la_magie(&self) -> bool {
        self.magie
    }

    fn sorts_connus(&self) -> Vec<Sort> {
        self.sorts.clone()
    }

    fn armes_du_joueur(&self) -> Vec<Arme> {
        self.armes.clone()
    }

    fn arme_rangee(&self, nom: &str) -> bool {
        self.rangees.contains(nom)
    }

    fn moment(&self) -> Moment {
        self.moment
    }

    fn genre(&self) -> &str {
        &self.genre
    }
}

/// Un combat sans personne, qui tient la place du vrai dans la boucle pendant que la session l'a.
fn combat_vide() -> Combat {
    Combat::nouveau(Des::truques(&[]), Vec::new(), OptionsCombat::default())
}

/// Les identifiants des combattants du combat de la session, par indice.
fn identifiants(session: &Session) -> Vec<Option<String>> {
    let nombre = session.combat.as_ref().map_or(0, |c| c.combattants.len());
    (0..nombre).map(|i| session.identifiant(i)).collect()
}

/// Les états visibles des combattants (jamais leurs PV).
fn etats(combat: &Combat) -> String {
    combat
        .ordre
        .iter()
        .filter_map(|&i| combat.combattant(i))
        .filter(|x| cote(x).is_some())
        .map(|x| format!("{} : {}", x.nom(), etat_visible(x)))
        .collect::<Vec<_>>()
        .join(" ; ")
}

fn decor(combat: &Combat) -> String {
    let texte = match combat.decor {
        Decor::Degage => "dégagé, rien pour s'abriter",
        Decor::Encombre => "encombré, on peut s'y mettre à couvert",
        Decor::Fortifie => "fortifié, de bons abris",
    };
    match combat.carte.as_ref().filter(|c| !c.lieu.is_empty()) {
        Some(carte) => format!("{texte} ; le lieu : {}", carte.lieu),
        None => texte.to_string(),
    }
}

/// Une distance de la carte, en mots : ce que le récit du MJ peut en dire (REGLES.md 7.11, une case fait 1,5 m).
fn distance_en_mots(cases: i32) -> &'static str {
    match cases {
        ..=1 => "au contact",
        2..=4 => "tout près",
        5..=8 => "à quelques mètres",
        9..=20 => "à bonne distance",
        _ => "loin",
    }
}

/// La ligne « Positions maintenant » du récit : où sont les autres par rapport au joueur à la fin des faits, en
/// mots. Les faits disent les déplacements dans l'ordre ; sans elle, le MJ racontait une distance de passage
/// (#110). Vide sans carte.
fn positions(combat: &Combat, joueur: usize) -> String {
    let Some(chez_toi) = combat.carte.as_ref().and(combat.position(joueur)) else {
        return String::new();
    };
    let autres: Vec<String> = combat
        .ordre
        .iter()
        .copied()
        .filter(|&i| i != joueur)
        .filter_map(|i| {
            let c = combat.combattant(i)?;
            let ici = combat.position(i)?;
            (c.conscient() && !c.hors_combat())
                .then(|| format!("{} {}", c.nom(), distance_en_mots(distance(ici, chez_toi))))
        })
        .collect();
    if autres.is_empty() {
        return String::new();
    }
    format!("Positions maintenant : {}.\n", autres.join(" ; "))
}

/// Les faits gardés depuis le dernier récit, que le MJ va recevoir : ils sont ensuite oubliés.
fn faits(ecran: &mut Ecran<'_>) -> String {
    let texte = if ecran.faits.is_empty() {
        AUCUN_FAIT.to_string()
    } else {
        ecran.faits.join("\n")
    };
    ecran.faits.clear();
    texte
}

/// Juste avant le menu du joueur : le MJ raconte ce qui s'est passé depuis son dernier tour. Il voit une copie du
/// combat en cours (son prompt dit ce que la situation ouvre), le temps du récit.
fn avant_le_menu(
    table: &mut Table<'_>,
    reglages: ReglagesDeCombat,
    fin: Fin,
    (combat, joueur): (&Combat, usize),
    ecran: &mut Ecran<'_>,
) -> Result<(), Interrompu> {
    if fin != Fin::EnCours || reglages.recit != Recit::ParRound || ecran.faits.is_empty() {
        return Ok(());
    }
    let faits = faits(ecran);
    let message = remplir(
        MESSAGE_RECIT,
        &[
            ("faits", &faits),
            ("etats", &etats(combat)),
            ("positions", &positions(combat, joueur)),
            ("decor", &decor(combat)),
        ],
    );
    table.session.combat = Some(combat.clone());
    let narration = table.raconter_le_combat(
        &message,
        &format!("[Combat : le round {} a été raconté.]", combat.round),
    );
    table.session.combat = None;
    if !narration.is_empty() {
        ecran.dire(&format!("\n{narration}"))?;
    }
    Ok(())
}

/// Un combat à pied d'une partie : l'écran du joueur, le MJ qui raconte, et la boucle du code.
pub struct CombatDePartie<'t, 'a> {
    pub table: &'t mut Table<'a>,
    pub ecran: Ecran<'a>,
    raconter: &'t mut Raconter<'t, 'a>,
    pub reglages: ReglagesDeCombat,
}

impl<'t, 'a> CombatDePartie<'t, 'a> {
    /// Le combat de la partie : la table (et sa session, où le MJ vient d'ouvrir le combat), la console du joueur,
    /// de quoi faire parler le MJ, et les réglages. La carte du combat est posée sur la console à chaque changement,
    /// puis rangée (`None`) à la fin.
    pub fn nouveau(
        table: &'t mut Table<'a>,
        console: Rc<RefCell<dyn Console + 'a>>,
        raconter: &'t mut Raconter<'t, 'a>,
        reglages: ReglagesDeCombat,
    ) -> Self {
        let mut ecran = Ecran::nouveau(console);
        ecran.pv_exacts = reglages.pv_exacts;
        ecran.choisir_sa_defense = reglages.choisir_sa_defense;
        Self {
            table,
            ecran,
            raconter,
            reglages,
        }
    }

    /// Mène le combat jusqu'à son terme : sa fin, ou une action que le MJ a close avec `fin_combat`.
    pub fn jouer(&mut self) -> Result<(), ArretDuCombat> {
        let resultat = self.jouer_le_combat();
        // le combat est fini : la page range sa carte
        if let Ok(mut console) = self.ecran.console.try_borrow_mut() {
            console.poser_le_combat(None);
        }
        resultat
    }

    /// Le plan du round par le LLM, si le réglage l'allume ; il nomme les combattants par leurs identifiants.
    fn planificateur(&self, ids: &Rc<RefCell<Vec<Option<String>>>>) -> Option<Planificateur<'a>> {
        if !self.reglages.pnj_par_le_llm {
            return None;
        }
        let ids = Rc::clone(ids);
        let planificateur = PlanificateurLLM::nouveau(self.table.serveur, move |_: &Combat, qui: usize| {
            ids.borrow().get(qui).cloned().flatten()
        });
        Some(PlanificateurLLM::dans_la_boucle(Rc::new(RefCell::new(
            planificateur,
        ))))
    }

    fn jouer_le_combat(&mut self) -> Result<(), ArretDuCombat> {
        let session = &mut self.table.session;
        if !session.a_pied() {
            return Ok(());
        }
        let Some(joueur) = session.indice(JOUEUR) else {
            return Ok(());
        };
        let ids = Rc::new(RefCell::new(identifiants(session)));
        let planificateur = self.planificateur(&ids);
        // La boucle prend le combat à la session
        let Some(combat) = self.table.session.combat.take() else {
            return Ok(());
        };
        // Une partie arrêtée avant le premier tour du joueur reprendra à l'ouverture du combat
        self.table.session.photographier_le_combat(&combat);
        let mut auto = ouvrir_le_combat(combat, joueur, &self.ecran, planificateur);
        loop {
            let retour = self.mener(&mut auto, joueur);
            // Le combat revient à la session : pour finir, pour que le MJ joue, ou parce que tout s'arrête
            self.table.session.combat = Some(std::mem::replace(&mut auto.combat, combat_vide()));
            match retour? {
                Retour::Fin(fin) => return self.finir(fin).map_err(ArretDuCombat::from),
                Retour::Sortie(sortie) => self.rendre_la_main(&sortie)?,
            }
            if !self.table.session.a_pied() {
                return Ok(()); // le MJ a fermé le combat
            }
            // Le MJ a rendu la main : la boucle reprend le combat, avec ceux qu'il a pu y faire entrer
            *ids.borrow_mut() = identifiants(&self.table.session);
            match self.table.session.combat.take() {
                Some(combat) => auto.combat = combat,
                None => return Ok(()),
            }
        }
    }

    /// Un passage de la boucle, le combat prêté à `auto`.
    fn mener(&mut self, auto: &mut CombatAuto<'a>, joueur: usize) -> Result<Retour, ArretDuCombat> {
        let vue = VueDuJoueur::de(&self.table.session, joueur);
        let table = &mut *self.table;
        let reglages = self.reglages;
        let mut recit = |fin: Fin, combat: &Combat, ecran: &mut Ecran<'a>| {
            if fin == Fin::EnCours {
                // Au début du tour du joueur, rien n'est à moitié joué : c'est là que la partie reprendra
                table.session.photographier_le_combat(combat);
            }
            avant_le_menu(table, reglages, fin, (combat, joueur), ecran)
        };
        let recit: &mut RecitDuCombat<'_, 'a> = &mut recit;
        mener_le_combat(&vue, auto, &mut self.ecran, Some(recit))
    }

    /// Parler, Autre action ou Fuir : le MJ joue cette action seulement, avec les outils d'un combat à pied.
    fn rendre_la_main(&mut self, sortie: &Sortie) -> Result<(), Interrompu> {
        let faits = faits(&mut self.ecran);
        let (message, outils) = if sortie.nature == Nature::Fuite {
            let s = &self.table.session;
            let noms: Vec<String> = sortie
                .poursuivants
                .iter()
                .filter_map(|&i| s.combat.as_ref()?.combattant(i).map(|c| c.nom().to_string()))
                .collect();
            let ids: Vec<String> = sortie
                .poursuivants
                .iter()
                .map(|&i| s.identifiant(i).unwrap_or_default())
                .collect();
            let message = remplir(
                MESSAGE_FUITE,
                &[
                    ("faits", &faits),
                    ("poursuivants", &noms.join(", ")),
                    ("identifiants", &ids.join(", ")),
                ],
            );
            let mut outils: BTreeSet<String> = OUTILS_A_PIED.iter().map(|o| o.to_string()).collect();
            outils.insert("debut_poursuite".to_string());
            (message, Some(outils))
        } else {
            let message = remplir(
                MESSAGE_ACTION,
                &[
                    ("faits", &faits),
                    ("texte", &sortie.texte),
                    ("cout", cout(sortie.nature)),
                ],
            );
            (message, None)
        };
        self.jouer_le_mj(&message, outils)
    }

    fn jouer_le_mj(&mut self, message: &str, outils: Option<BTreeSet<String>>) -> Result<(), Interrompu> {
        self.table.session.main_du_mj = outils;
        let mut jouer_tour = |table: &mut Table<'a>| table.tour(message);
        let resultat = (self.raconter)(self.table, &mut jouer_tour);
        self.table.session.main_du_mj = None;
        resultat
    }

    // -- La fin

    fn finir(&mut self, fin: Fin) -> Result<(), Interrompu> {
        for ligne in lignes_de_fin(fin) {
            self.ecran.dire(&ligne)?;
        }
        if self.reglages.recit != Recit::Aucun {
            let (issue, suite) = issue(fin);
            let faits = faits(&mut self.ecran);
            let etats = self.table.session.combat.as_ref().map(etats).unwrap_or_default();
            let message = remplir(
                MESSAGE_FIN,
                &[
                    ("issue", issue),
                    ("faits", &faits),
                    ("etats", &etats),
                    ("suite", suite),
                ],
            );
            self.jouer_le_mj(&message, Some(BTreeSet::from(["fin_combat".to_string()])))?;
        }
        if let Some(c) = &self.table.session.combat {
            // le MJ n'a pas répondu, ou n'a pas appelé fin_combat : le code la ferme
            let moments_forts = moments_forts(c, fin);
            self.table
                .session
                .appeler("fin_combat", json!({"moments_forts": moments_forts}));
        }
        Ok(())
    }
}

/// Les moments forts qu'écrit le code quand le MJ ne ferme pas le combat.
fn moments_forts(c: &Combat, fin: Fin) -> String {
    let adversaires: Vec<String> = c
        .ordre
        .iter()
        .filter_map(|&i| c.combattant(i))
        .filter(|x| cote(x) == Some("ennemis"))
        .map(|x| x.nom().to_string())
        .collect();
    let adversaires = if adversaires.is_empty() {
        "personne".to_string()
    } else {
        adversaires.join(", ")
    };
    let issue = match fin {
        Fin::Victoire => "Les ennemis ne tenaient plus.",
        Fin::Defaite => "Le personnage est resté à terre.",
        Fin::Essouffle | Fin::EnCours => "Le combat s'est essoufflé.",
    };
    let pluriel = if c.round > 1 { "s" } else { "" };
    format!("Combat contre {adversaires}, {} round{pluriel}. {issue}", c.round)
}

#[cfg(test)]
mod tests;
