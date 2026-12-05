//! Le tour du joueur dans un combat à pied : l'écran, le menu d'actions légales, ses réactions et la boucle.
//!
//! Référence : REGLES.md 7.8. Le moteur construit le menu : chaque entrée est légale, ou grisée avec sa raison. Les
//! ennemis ne montrent que leur état (indemne, blessé, gravement blessé, à terre, en fuite, rendu), jamais leurs PV,
//! sauf si le joueur le demande. « Parler » et « Autre action » rendent la main au MJ pour cette action seulement ;
//! « Fuir » ouvre une poursuite.
//!
//! Le joueur parle au combat par une [`Console`] (le menu se pose par `choisir`, la carte par `poser_le_combat`).
//! La session de la partie (les outils du MJ, pas encore portés) fournit ce que le menu attend d'elle par le trait
//! [`SessionDuCombat`]. Les combattants sont désignés par leur indice dans le [`Combat`], comme dans le moteur.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use thiserror::Error;

use crate::choix::OptionChoix;
use crate::combat::{
    A_PIED, ActionImpossible, BonusMajeure, Combat, Combattant, Couvert, Decor, Defense, Moral, Partage,
    RapportAttaque, TypeAction,
};
use crate::combat_auto::{
    Action, CombatAuto, Fin, Geste, Planificateur, RapportTour, Reactions, cote, en_lice, executer,
};
use crate::console::{Console, Interrompu};
use crate::deplacements;
use crate::equipement::{Arme, Recharge};
use crate::grille::{Abri, Case, distance};
use crate::magie::{self, Effet, ProprieteSort, RapportSort, Scene, Sort};
use crate::personnage::{Etat, Personnage};
use crate::resolution::{Issue, Resultat, chance_de_reussite};
use crate::temps::Moment;
use crate::vue_combat;

pub use crate::vue_combat::etat_visible;

/// Secondes, entre deux actions de PNJ : le temps de lire.
pub const PAUSE_ENTRE_LES_ACTIONS: f64 = 0.6;

/// Le titre du menu principal du tour du joueur.
pub const MENU_DU_TOUR: &str = "C'est ton tour. Que fais-tu ?";

// --- Ce que le menu attend de la session -------------------------------------------------------------------------

/// Ce que le tour du joueur demande à la session de la partie (la `Session` des outils du MJ dans la 0.3).
pub trait SessionDuCombat {
    /// L'indice du personnage du joueur dans le combat.
    fn joueur(&self) -> usize;

    /// L'univers a la magie, et des domaines.
    fn a_la_magie(&self) -> bool;

    /// Les sorts que le joueur connaît (tous ceux de ses deux domaines), dans l'ordre de l'univers ; aucun sans la
    /// magie.
    fn sorts_connus(&self) -> Vec<Sort>;

    /// Les armes que le joueur possède, plus ses armes implantées ; sans inventaire, toute l'armurerie de l'univers.
    fn armes_du_joueur(&self) -> Vec<Arme>;

    /// Vrai si cette arme est rangée au fond de son sac : la sortir coûte une action simple (REGLES.md 13.9).
    fn arme_rangee(&self, nom: &str) -> bool;

    /// Le moment de la partie (les soins magiques en dépendent).
    fn moment(&self) -> Moment;

    /// Le genre de l'univers (« Horreur » : chaque sort coûte aussi de la Santé mentale).
    fn genre(&self) -> &str;
}

// --- Ce que le joueur voit ---------------------------------------------------------------------------------------

/// Tout ce par quoi le combat parle au joueur et l'interroge, et ses réglages.
///
/// La console est partagée avec les réactions du joueur ([`ReactionsDuJoueur`]), qui l'interrogent pendant les
/// actions des PNJ. Quand le joueur arrête la partie pendant une de ces questions, ou pendant le récit d'un tour de
/// PNJ, l'écran s'en souvient ([`Ecran::interrompu`]) et la boucle rend [`Interrompu`] dès qu'elle reprend la main.
pub struct Ecran<'a> {
    pub console: Rc<RefCell<dyn Console + 'a>>,
    /// Les PV exacts des ennemis, au lieu de leur seul état.
    pub pv_exacts: bool,
    /// « Je choisis ma défense » : esquiver ou riposter, au lieu du code.
    pub choisir_sa_defense: bool,
    pub pause: Box<dyn FnMut(f64) + 'a>,
    pub delai: f64,
    /// Ce qui s'est passé depuis le dernier récit du MJ.
    pub faits: Vec<String>,
    interrompu: Rc<Cell<bool>>,
}

impl<'a> Ecran<'a> {
    /// Un écran sur cette console, avec les réglages par défaut : l'état des ennemis seulement, la défense choisie par
    /// le code, une vraie pause entre les actions des PNJ.
    pub fn nouveau(console: Rc<RefCell<dyn Console + 'a>>) -> Self {
        Self {
            console,
            pv_exacts: false,
            choisir_sa_defense: false,
            pause: Box::new(|secondes| std::thread::sleep(Duration::from_secs_f64(secondes.max(0.0)))),
            delai: PAUSE_ENTRE_LES_ACTIONS,
            faits: Vec::new(),
            interrompu: Rc::new(Cell::new(false)),
        }
    }

    /// Vrai si le joueur a arrêté la partie pendant que le code avait la main.
    pub fn interrompu(&self) -> bool {
        self.interrompu.get()
    }

    fn noter<T>(&self, resultat: Result<T, Interrompu>) -> Result<T, Interrompu> {
        if resultat.is_err() {
            self.interrompu.set(true);
        }
        resultat
    }

    /// Écrit pour le joueur.
    pub fn dire(&self, texte: &str) -> Result<(), Interrompu> {
        let resultat = match self.console.try_borrow_mut() {
            Ok(mut console) => console.sortie(texte),
            Err(_) => Err(Interrompu),
        };
        self.noter(resultat)
    }

    /// Pose un choix au joueur ; rend l'indice de l'option choisie.
    pub fn choisir(&self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
        let resultat = match self.console.try_borrow_mut() {
            Ok(mut console) => console.choisir(titre, options),
            Err(_) => Err(Interrompu),
        };
        self.noter(resultat)
    }

    /// Pose une question au joueur ; rend sa réponse.
    pub fn entree(&self, invite: &str) -> Result<String, Interrompu> {
        let resultat = match self.console.try_borrow_mut() {
            Ok(mut console) => console.entree(invite),
            Err(_) => Err(Interrompu),
        };
        self.noter(resultat)
    }

    /// Montre ce qui vient de se passer, et le garde pour le récit. `produire(pv_exacts)` rend les lignes. Le MJ ne
    /// reçoit jamais les PV exacts des ennemis, même si le joueur les voit.
    pub fn fait(&mut self, produire: impl Fn(bool) -> Vec<String>, titre: &str) -> Result<(), Interrompu> {
        let lignes = produire(self.pv_exacts);
        if !lignes.is_empty() {
            let mut tout: Vec<String> = Vec::new();
            if !titre.is_empty() {
                tout.push(titre.to_string());
            }
            tout.extend(lignes.iter().cloned());
            self.dire(&tout.join("\n"))?;
        }
        let gardees = if self.pv_exacts { produire(false) } else { lignes };
        self.faits.extend(gardees);
        Ok(())
    }
}

/// Un jet, tel que le joueur le lit : « 07 pour 50 : réussite ».
pub fn jet(resultat: &Resultat) -> String {
    format!(
        "{:02} pour {} : {}",
        resultat.jet,
        resultat.valeur,
        resultat.degre.libelle()
    )
}

fn du_cote_du_joueur(combattant: &Combattant) -> bool {
    cote(combattant) == Some("joueurs")
}

fn etat_chiffre(combattant: &Combattant, pv_exacts: bool) -> String {
    let fiche = &combattant.fiche;
    if du_cote_du_joueur(combattant) || pv_exacts {
        let grave = if fiche.blessure_grave() {
            ", blessure grave"
        } else {
            ""
        };
        let etat = if fiche.etat() == Etat::Actif {
            String::new()
        } else {
            format!(", {}", fiche.etat().valeur())
        };
        return format!("{}/{} PV{grave}{etat}", fiche.pv(), fiche.pv_max());
    }
    etat_visible(combattant).to_string()
}

/// Ce qui reste du budget du round : « 2 déplacements, 1 action simple, 1 action mineure ».
pub fn budget_restant(combattant: &Combattant) -> String {
    let restants = [
        (combattant.budget.restants(TypeAction::Deplacement), "déplacement"),
        (combattant.budget.restants(TypeAction::Simple), "action simple"),
        (combattant.budget.restants(TypeAction::Mineure), "action mineure"),
    ];
    restants
        .iter()
        .map(|(n, nom)| format!("{n} {nom}{}", if *n > 1 { "s" } else { "" }))
        .collect::<Vec<_>>()
        .join(", ")
}

fn arme_et_munitions(combattant: &Combattant) -> String {
    let Some(arme) = &combattant.arme else {
        let a_tes_pieds = combattant
            .arme_lachee
            .as_ref()
            .map_or_else(String::new, |a| format!(" ({} à tes pieds)", a.nom));
        return format!("à mains nues{a_tes_pieds}");
    };
    let mut texte = arme.nom.clone();
    if arme.munitions.is_some() {
        let capacite = arme.chargeur().map_or(0, |c| c.capacite);
        texte += &format!(" ({}/{capacite})", combattant.munitions_restantes().unwrap_or(0));
    }
    if combattant.arme_enrayee.as_ref() == Some(arme) {
        texte += ", enrayée";
    }
    texte
}

fn nom_de(combat: &Combat, qui: usize) -> String {
    combat
        .combattant(qui)
        .map_or_else(String::new, |c| c.nom().to_string())
}

/// L'écran du joueur : le round, le décor, l'initiative, chacun avec son état, et ce qu'il a en main.
pub fn ecran_du_combat(combat: &Combat, joueur: usize, pv_exacts: bool) -> Vec<String> {
    let ordre: Vec<String> = combat
        .ordre
        .iter()
        .filter_map(|&i| {
            let c = combat.combattant(i)?;
            cote(c)?;
            let fleche = if combat.au_tour_de() == Some(i) {
                "→ "
            } else {
                ""
            };
            Some(format!("{fleche}{} ({})", c.nom(), etat_chiffre(c, pv_exacts)))
        })
        .collect();
    let lieu = match &combat.carte {
        Some(carte) => format!("{} ({})", carte.lieu, combat.decor.valeur()),
        None => format!("décor {}", combat.decor.valeur()),
    };
    let mut lignes = vec![
        format!("— Round {} — {lieu} —", combat.round),
        format!("Initiative : {}", ordre.join(" ; ")),
    ];
    let Some(j) = combat.combattant(joueur) else {
        return lignes;
    };
    let couvert = if j.couvert != Couvert::Aucun {
        ", à couvert"
    } else {
        ""
    };
    let mut toi = format!(
        "Toi : {}{couvert} ; {}",
        etat_chiffre(j, pv_exacts),
        arme_et_munitions(j)
    );
    if let Some(perso) = j.fiche.personnage() {
        let perso = perso.borrow();
        if perso.pm_max() != 0 {
            toi += &format!(" ; {}/{} PM", perso.pm, perso.pm_max());
        }
    }
    lignes.push(toi);
    if combat.carte.is_some() && combat.position(joueur).is_some() {
        let autres: Vec<String> = combat
            .ordre
            .iter()
            .copied()
            .filter(|&i| i != joueur && combat.position(i).is_some())
            .filter_map(|i| {
                let c = combat.combattant(i)?;
                (c.conscient() && !c.hors_combat())
                    .then(|| format!("{} {}", c.nom(), position(combat, i, joueur, None)))
            })
            .collect();
        if !autres.is_empty() {
            lignes.push(format!("Positions : {}", autres.join(" ; ")));
        }
    }
    lignes
}

/// Où est quelqu'un par rapport au joueur, en mots (REGLES.md 7.11) : la distance, et ce qui le protège de toi.
/// `ou` : une case où il est passé (un déplacement du journal), au lieu de celle où il est maintenant.
pub fn position(combat: &Combat, qui: usize, joueur: usize, ou: Option<Case>) -> String {
    let (Some(carte), Some(ici), Some(chez_toi)) = (
        &combat.carte,
        ou.or_else(|| combat.position(qui)),
        combat.position(joueur),
    ) else {
        return String::new();
    };
    let ecart = distance(ici, chez_toi);
    let mut texte = if ecart == 1 {
        "au contact".to_string()
    } else {
        format!("à {ecart} cases")
    };
    let abri = carte.abri_entre(chez_toi, ici);
    if abri == Abri::Coupe {
        texte += ", hors de ta ligne de tir";
    } else if abri != Abri::Aucun && ecart > 1 {
        texte += if abri == Abri::Lourd {
            ", à couvert lourd"
        } else {
            ", à couvert"
        };
    }
    texte
}

/// Le personnage du joueur : le premier combattant, dans l'ordre d'initiative, dont la fiche est un personnage.
pub fn le_joueur(combat: &Combat) -> Option<usize> {
    combat.ordre.iter().copied().find(|&i| {
        combat
            .combattant(i)
            .is_some_and(|c| c.fiche.personnage().is_some())
    })
}

/// Donne la carte du combat à jour à celui qui l'affiche (la page, par la console). `destinations` : celles du menu
/// « Où vas-tu ? » qui attend la réponse du joueur.
pub fn montrer_la_carte(combat: &Combat, ecran: &Ecran<'_>, destinations: &[(String, Case)]) {
    let vue = vue_combat::vue(Some(combat), le_joueur(combat), ecran.pv_exacts, destinations);
    if let Ok(mut console) = ecran.console.try_borrow_mut() {
        console.poser_le_combat(vue);
    }
}

// --- Le journal des jets -----------------------------------------------------------------------------------------

fn blessure(rapport: &RapportAttaque, victime: Option<&Combattant>, pv_exacts: bool) -> Vec<String> {
    let Some(b) = &rapport.blessure else {
        return Vec::new();
    };
    let touche = rapport.touche.as_deref().unwrap_or_default();
    let du_joueur = victime.is_some_and(du_cote_du_joueur);
    let armure = if rapport.protection != 0 {
        format!(", l'armure en arrête {}", rapport.protection)
    } else {
        String::new()
    };
    let mut lignes = if du_joueur || pv_exacts {
        vec![format!(
            "  → {touche} est touché : {} dégâts{armure}. PV {} → {}.",
            rapport.degats_bruts, b.pv_avant, b.pv_apres
        )]
    } else {
        vec![format!(
            "  → {touche} est touché ({} dégâts{armure}).",
            rapport.degats_bruts
        )]
    };
    if b.blessure_grave {
        lignes.push("  → BLESSURE GRAVE !".to_string());
    }
    if let Some(test) = &b.test_constitution {
        lignes.push(format!("  → Test de Constitution : {}.", jet(test)));
    }
    if b.etat != Etat::Actif {
        let etat = if du_joueur { b.etat.valeur() } else { "à terre" };
        lignes.push(format!("  → {touche} est {etat}."));
    }
    lignes
}

/// Les lignes des jets d'une attaque, les mêmes que le MJ reçoit pour raconter.
pub fn lignes_de_l_attaque(rapport: &RapportAttaque, combat: &Combat, pv_exacts: bool) -> Vec<String> {
    let mut lignes = vec![format!(
        "  {} attaque {} : {}.",
        rapport.attaquant,
        rapport.cible,
        jet(&rapport.attaque)
    )];
    if let Some(defense) = &rapport.defense {
        lignes.push(format!("  {} se défend : {}.", rapport.cible, jet(defense)));
    }
    match &rapport.touche {
        Some(touche) if rapport.blessure.is_some() => {
            // le dernier de ce nom, comme le dictionnaire par nom de la 0.3
            let victime = combat
                .ordre
                .iter()
                .rev()
                .filter_map(|&i| combat.combattant(i))
                .find(|c| c.nom() == touche);
            lignes.extend(blessure(rapport, victime, pv_exacts));
        }
        Some(touche) => lignes.push(format!("  → {touche} est touché, sans effet.")),
        None if rapport.issue == Issue::Defenseur => lignes.push("  → Le coup est évité.".to_string()),
        None => lignes.push("  → Raté.".to_string()),
    }
    lignes.extend(rapport.effets.iter().map(|effet| format!("  → {effet}")));
    lignes
}

fn texte_du_geste(geste: Geste, qui: &str) -> Option<String> {
    Some(match geste {
        Geste::Fuir => format!("{qui} court vers la sortie."),
        Geste::Ramasser => format!("{qui} ramasse son arme."),
        Geste::Debloquer => format!("{qui} débloque son arme."),
        Geste::Recharger => format!("{qui} recharge."),
        Geste::Couvert => format!("{qui} se met à couvert."),
        Geste::Viser => format!("{qui} prend le temps de viser."),
        Geste::SeDeplacer => format!("{qui} se déplace."),
        Geste::Attaquer => return None,
    })
}

/// Ce qui s'est passé pendant un tour, en lignes.
pub fn lignes_du_tour(rapport: &RapportTour, combat: &Combat, pv_exacts: bool) -> Vec<String> {
    let qui = nom_de(combat, rapport.qui);
    let mut lignes = Vec::new();
    if let Some(m) = &rapport.moral {
        let declencheurs = m.declencheurs.join(" ; ");
        match &m.test {
            None => {
                // il a choisi de partir, sans test : le plan du round
                let choix = if m.moral == Moral::EnFuite {
                    "s'enfuir"
                } else {
                    "se rendre"
                };
                lignes.push(format!(
                    "  {qui} est éprouvé ({declencheurs}) et choisit de {choix}."
                ));
            }
            Some(test) => {
                let verbe = match m.moral {
                    Moral::Normal => "tient bon",
                    Moral::EnFuite => "craque et s'enfuit",
                    Moral::Rendu => "craque et se rend",
                    Moral::Parti => "",
                };
                lignes.push(format!(
                    "  {qui} est éprouvé ({declencheurs}). Moral : {} → {verbe}.",
                    jet(test)
                ));
            }
        }
    }
    let joueur = le_joueur(combat);
    for evenement in &rapport.evenements {
        if let Some(attaque) = &evenement.attaque {
            lignes.extend(lignes_de_l_attaque(attaque, combat, pv_exacts));
        } else if let Some(texte) = texte_du_geste(evenement.action.geste, &qui) {
            let mut ligne = format!("  {texte}");
            if let (Geste::SeDeplacer, Some(_), Some(j), Some(vers)) = (
                evenement.action.geste,
                &combat.carte,
                joueur,
                evenement.action.vers,
            ) && j != rapport.qui
                && combat.position(j).is_some()
            {
                let ou = position(combat, rapport.qui, j, Some(vers));
                ligne = format!("  {qui} se déplace : le voilà {ou}.");
            }
            lignes.push(ligne);
        }
    }
    if rapport.passe() && rapport.moral.is_none() {
        lignes.push(format!("  {qui} ne fait rien."));
    }
    lignes.extend(lignes_de_fin_de_tour(rapport));
    lignes
}

/// Ce que la fin d'un tour déclenche : les mourants qui testent, les effets persistants qui mordent.
pub fn lignes_de_fin_de_tour(rapport: &RapportTour) -> Vec<String> {
    let mut lignes: Vec<String> = rapport
        .mourants
        .iter()
        .map(|(nom, test)| format!("  {nom} agonise. Constitution : {}.", jet(test)))
        .collect();
    for s in &rapport.sauvegardes {
        let degats = if s.degats != 0 {
            format!(", {} dégâts", s.degats)
        } else {
            String::new()
        };
        let fin = if s.fini { " : l'effet s'arrête." } else { "." };
        lignes.push(format!(
            "  {} : {}, sauvegarde {}{degats}{fin}",
            s.qui,
            s.sort,
            jet(&s.test)
        ));
    }
    lignes
}

/// Les lignes d'un sort lancé.
pub fn lignes_du_sort(rapport: &RapportSort, combat: &Combat, pv_exacts: bool) -> Vec<String> {
    let mut lignes = vec![format!(
        "  {} lance {} : {} ({} PM).",
        rapport.lanceur,
        rapport.sort.nom,
        jet(&rapport.test),
        rapport.pm_depenses
    )];
    if rapport.pv_puises != 0 {
        lignes.push(format!(
            "  → À court de PM, il y laisse {} PV.",
            rapport.pv_puises
        ));
    }
    for cible in &rapport.cibles {
        if let Some(attaque) = &cible.attaque {
            lignes.extend(
                lignes_de_l_attaque(attaque, combat, pv_exacts)
                    .into_iter()
                    .skip(1),
            );
        } else if cible.gain != 0 {
            lignes.push(format!("  → {} récupère {} PV.", cible.qui, cible.gain));
        } else if !cible.effet.is_empty() {
            lignes.push(format!("  → {} : {}.", cible.qui, cible.effet));
        }
    }
    if !rapport.retour.is_empty() {
        lignes.push(format!("  → {}", rapport.retour));
    }
    lignes
}

// --- Les réactions du joueur -------------------------------------------------------------------------------------

/// Les choix du joueur pendant les actions : sa défense (s'il l'a demandé) et le bonus de ses réussites majeures.
pub struct ReactionsDuJoueur<'a> {
    pub joueur: usize,
    fiche: Option<Partage<Personnage>>,
    console: Rc<RefCell<dyn Console + 'a>>,
    choisir_sa_defense: bool,
    interrompu: Rc<Cell<bool>>,
}

impl<'a> ReactionsDuJoueur<'a> {
    /// Les réactions de ce joueur, posées par la console de cet écran (et selon son réglage « je choisis ma
    /// défense »).
    pub fn nouveau(combat: &Combat, joueur: usize, ecran: &Ecran<'a>) -> Self {
        Self {
            joueur,
            fiche: combat
                .combattant(joueur)
                .and_then(|c| c.fiche.personnage().cloned()),
            console: Rc::clone(&ecran.console),
            choisir_sa_defense: ecran.choisir_sa_defense,
            interrompu: Rc::clone(&ecran.interrompu),
        }
    }

    fn est_le_joueur(&self, combattant: &Combattant) -> bool {
        match (combattant.fiche.personnage(), &self.fiche) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    fn choisir(&self, titre: &str, options: &[OptionChoix]) -> Option<usize> {
        let resultat = match self.console.try_borrow_mut() {
            Ok(mut console) => console.choisir(titre, options),
            Err(_) => Err(Interrompu),
        };
        if resultat.is_err() {
            self.interrompu.set(true);
        }
        resultat.ok()
    }
}

impl Reactions for ReactionsDuJoueur<'_> {
    fn defense(&mut self, combat: &Combat, attaquant: usize, cible: usize) -> Option<Defense> {
        if cible != self.joueur || !self.choisir_sa_defense || self.interrompu.get() {
            return None;
        }
        let chance = |d| chance_de_reussite(combat.valeur_de_defense(cible, d).unwrap_or(0), true);
        let options = [
            OptionChoix::possible(format!("Esquiver ({} % de réussir)", chance(Defense::Esquive))),
            OptionChoix::possible(format!("Riposter ({} % de réussir)", chance(Defense::Riposte))),
        ];
        let titre = format!("{} t'attaque. Comment réagis-tu ?", nom_de(combat, attaquant));
        match self.choisir(&titre, &options)? {
            0 => Some(Defense::Esquive),
            _ => Some(Defense::Riposte),
        }
    }

    fn bonus_majeure(
        &mut self,
        source: &Combattant,
        _victime: &Combattant,
        options: &[BonusMajeure],
    ) -> BonusMajeure {
        if !self.est_le_joueur(source) || self.interrompu.get() {
            return BonusMajeure::DeSupplementaire;
        }
        let libelles: Vec<OptionChoix> = options
            .iter()
            .map(|o| OptionChoix::possible(o.valeur()))
            .collect();
        self.choisir("Réussite majeure ! Quel bonus ?", &libelles)
            .and_then(|i| options.get(i).copied())
            .unwrap_or(BonusMajeure::DeSupplementaire)
    }
}

// --- Le menu -----------------------------------------------------------------------------------------------------

/// Pourquoi la boucle du joueur s'arrête.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Nature {
    FinDuTour,
    Parler,
    AutreAction,
    Fuite,
}

impl Nature {
    pub const TOUTES: [Nature; 4] = [
        Nature::FinDuTour,
        Nature::Parler,
        Nature::AutreAction,
        Nature::Fuite,
    ];

    pub fn valeur(self) -> &'static str {
        match self {
            Nature::FinDuTour => "fin du tour",
            Nature::Parler => "parler",
            Nature::AutreAction => "autre action",
            Nature::Fuite => "fuite",
        }
    }

    pub fn depuis_valeur(valeur: &str) -> Option<Self> {
        Self::TOUTES.into_iter().find(|n| n.valeur() == valeur)
    }
}

/// Pourquoi la boucle du joueur s'arrête : il finit son tour, rend la main au MJ pour une action (avec ce qu'il a
/// écrit), ou fuit (avec ceux qui le poursuivent, par leur indice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sortie {
    pub nature: Nature,
    pub texte: String,
    pub poursuivants: Vec<usize>,
}

impl Sortie {
    /// Une sortie sans texte ni poursuivants.
    pub fn nouvelle(nature: Nature) -> Self {
        Self {
            nature,
            texte: String::new(),
            poursuivants: Vec::new(),
        }
    }

    /// Le joueur rend la main au MJ pour cette action.
    pub fn avec_texte(nature: Nature, texte: impl Into<String>) -> Self {
        Self {
            texte: texte.into(),
            ..Self::nouvelle(nature)
        }
    }
}

/// Une arme que le joueur peut prendre en main : l'arme à ses pieds, ou une de celles qu'il possède.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmeEnReserve {
    pub libelle: String,
    pub arme: Arme,
    /// Rangée au fond du sac : la sortir coûte une action simple.
    pub rangee: bool,
}

/// Ce que fait une entrée du menu quand le joueur la choisit (la fonction de l'entrée, dans la 0.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Faire {
    ChoisirUneCible,
    Viser,
    Recharger,
    Debloquer,
    ChangerDArme(Vec<ArmeEnReserve>),
    SeMettreACouvert,
    ChoisirOuAller,
    ChoisirUnSort,
    /// Les mourants à stabiliser, tels qu'au moment du menu.
    Stabiliser(Vec<usize>),
    Parler,
    AutreAction,
    ConfirmerLaFuite,
    TerminerLeTour,
}

/// Une entrée du menu : son option (grisée avec sa raison, ou active), et ce qu'elle fait si elle est active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entree {
    pub option: OptionChoix,
    pub faire: Option<Faire>,
}

impl Entree {
    fn grisee_ou(libelle: impl Into<String>, raison: impl Into<String>, faire: Faire) -> Self {
        let option = OptionChoix::grisee(libelle, raison);
        let faire = option.active().then_some(faire);
        Self { option, faire }
    }
}

/// Pourquoi le budget du round ne permet plus cette action, ou rien s'il la permet.
fn raison_du_budget(combattant: &Combattant, action: TypeAction) -> String {
    if combattant.budget.peut(action) {
        return String::new();
    }
    match action {
        TypeAction::Deplacement => "plus de déplacement possible ce round",
        TypeAction::Simple if combattant.budget.utilise(TypeAction::Deplacement) == 2 => {
            "tu t'es déplacé deux fois"
        }
        TypeAction::Simple => "action simple déjà utilisée",
        TypeAction::Mineure => "action mineure déjà utilisée",
    }
    .to_string()
}

/// Le tour du joueur : construit le menu, exécute ce qu'il choisit, rend ses résultats par l'écran.
pub struct TourDuJoueur<'t, 'a> {
    pub session: &'t dyn SessionDuCombat,
    pub auto: &'t mut CombatAuto<'a>,
    pub ecran: &'t mut Ecran<'a>,
    pub joueur: usize,
}

impl<'t, 'a> TourDuJoueur<'t, 'a> {
    /// Le tour du joueur de cette session, dans cette boucle.
    pub fn nouveau(
        session: &'t dyn SessionDuCombat,
        auto: &'t mut CombatAuto<'a>,
        ecran: &'t mut Ecran<'a>,
    ) -> Self {
        let joueur = session.joueur();
        Self {
            session,
            auto,
            ecran,
            joueur,
        }
    }

    fn combat(&self) -> &Combat {
        &self.auto.combat
    }

    fn j(&self) -> Option<&Combattant> {
        self.auto.combat.combattant(self.joueur)
    }

    // -- La boucle

    /// Joue le tour du joueur jusqu'à ce qu'il le finisse, rende la main au MJ ou fuie.
    pub fn jouer(&mut self) -> Result<Sortie, Interrompu> {
        let ecran = ecran_du_combat(self.combat(), self.joueur, self.ecran.pv_exacts);
        self.ecran.dire(&format!("\n{}", ecran.join("\n")))?;
        loop {
            let entrees = self.entrees();
            let rien = entrees
                .split_last()
                .is_none_or(|(_, avant)| !avant.iter().any(|e| e.option.active()));
            if rien {
                self.ecran.dire("  Plus rien à faire : ton tour se termine.")?;
                return Ok(Sortie::nouvelle(Nature::FinDuTour));
            }
            let reste = self.j().map(budget_restant).unwrap_or_default();
            self.ecran.dire(&format!("\nIl te reste : {reste}"))?;
            montrer_la_carte(self.combat(), self.ecran, &[]);
            let options: Vec<OptionChoix> = entrees.iter().map(|e| e.option.clone()).collect();
            let choix = self.ecran.choisir(MENU_DU_TOUR, &options)?;
            if let Some(faire) = entrees.get(choix).and_then(|e| e.faire.as_ref())
                && let Some(sortie) = self.faire(faire)?
            {
                return Ok(sortie);
            }
            if self.auto.fin() != Fin::EnCours {
                return Ok(Sortie::nouvelle(Nature::FinDuTour));
            }
        }
    }

    /// Les entrées du menu, dans l'ordre : chacune légale, ou grisée avec sa raison.
    pub fn entrees(&self) -> Vec<Entree> {
        let Some(j) = self.j() else {
            return vec![Entree {
                option: OptionChoix::possible("Terminer le tour"),
                faire: Some(Faire::TerminerLeTour),
            }];
        };
        let mut entrees = vec![self.attaquer(j), self.viser(j), self.recharger(j)];
        if j.arme_enrayee.is_some() && j.arme_enrayee == j.arme {
            entrees.push(self.debloquer(j));
        }
        entrees.push(self.changer_d_arme(j));
        entrees.push(if self.combat().carte.is_some() {
            self.se_deplacer(j)
        } else {
            self.se_mettre_a_couvert(j)
        });
        if self.session.a_la_magie() && !self.session.sorts_connus().is_empty() {
            entrees.push(self.lancer_un_sort(j));
        }
        let combat = self.combat();
        let allies = combat
            .ordre
            .iter()
            .any(|&a| a != self.joueur && combat.combattant(a).is_some_and(du_cote_du_joueur));
        if allies {
            entrees.push(self.stabiliser(j));
        }
        entrees.push(Entree::grisee_ou(
            "Parler (action mineure)",
            raison_du_budget(j, TypeAction::Mineure),
            Faire::Parler,
        ));
        entrees.push(Entree::grisee_ou(
            "Autre action… (action simple)",
            raison_du_budget(j, TypeAction::Simple),
            Faire::AutreAction,
        ));
        entrees.push(self.fuir(j));
        entrees.push(Entree {
            option: OptionChoix::possible("Terminer le tour"),
            faire: Some(Faire::TerminerLeTour),
        });
        entrees
    }

    /// Fait ce que l'entrée choisie fait ; une sortie si la boucle du joueur s'arrête.
    pub fn faire(&mut self, faire: &Faire) -> Result<Option<Sortie>, Interrompu> {
        match faire {
            Faire::ChoisirUneCible => self.choisir_une_cible(),
            Faire::Viser => {
                let j = self.joueur;
                self.action(|c| c.viser(j), "  Tu prends le temps de viser.")
            }
            Faire::Recharger => {
                let j = self.joueur;
                self.action(|c| c.recharger(j), "  Tu recharges.")
            }
            Faire::Debloquer => {
                let j = self.joueur;
                self.action(|c| c.debloquer(j), "  Tu débloques ton arme.")
            }
            Faire::ChangerDArme(armes) => self.choisir_une_arme(armes),
            Faire::SeMettreACouvert => {
                let j = self.joueur;
                self.action(
                    |c| c.se_mettre_a_couvert(j).map(|_| ()),
                    "  Tu te mets à couvert.",
                )
            }
            Faire::ChoisirOuAller => self.choisir_ou_aller(),
            Faire::ChoisirUnSort => self.choisir_un_sort(),
            Faire::Stabiliser(mourants) => self.choisir_qui_stabiliser(mourants),
            Faire::Parler => self.rendre_la_main(Nature::Parler, TypeAction::Mineure, "Ce que tu dis : "),
            Faire::AutreAction => {
                self.rendre_la_main(Nature::AutreAction, TypeAction::Simple, "Ce que tu fais : ")
            }
            Faire::ConfirmerLaFuite => self.confirmer_la_fuite(),
            Faire::TerminerLeTour => Ok(Some(Sortie::nouvelle(Nature::FinDuTour))),
        }
    }

    // -- Ce qui se passe quand il choisit

    /// Le moteur peut refuser l'action : le joueur lit pourquoi, et son tour continue.
    fn essayer<T>(&self, resultat: Result<T, ActionImpossible>) -> Result<Option<T>, Interrompu> {
        match resultat {
            Ok(valeur) => Ok(Some(valeur)),
            Err(erreur) => {
                self.ecran.dire(&format!("  Impossible : {}", erreur.0))?;
                Ok(None)
            }
        }
    }

    /// Un sous-menu avec « Retour » en dernier ; `None` si le joueur revient.
    fn sous_menu(&self, titre: &str, mut options: Vec<OptionChoix>) -> Result<Option<usize>, Interrompu> {
        let n = options.len();
        options.push(OptionChoix::possible("Retour"));
        let choix = self.ecran.choisir(titre, &options)?;
        Ok((choix != n).then_some(choix))
    }

    fn adversaires(&self) -> Vec<usize> {
        en_lice(self.combat(), "ennemis")
    }

    fn action(
        &mut self,
        faire: impl FnOnce(&mut Combat) -> Result<(), ActionImpossible>,
        texte: &str,
    ) -> Result<Option<Sortie>, Interrompu> {
        let resultat = faire(&mut self.auto.combat);
        if self.essayer(resultat)?.is_some() {
            self.ecran.fait(|_| vec![texte.to_string()], "")?;
        }
        Ok(None)
    }

    // -- Attaquer, viser, recharger

    fn attaquer(&self, j: &Combattant) -> Entree {
        let arme = j.arme_en_main();
        let mut raison = raison_du_budget(j, TypeAction::Simple);
        if raison.is_empty() && arme.zone.as_deref().is_some_and(|z| !z.is_empty()) {
            raison = format!("{} est une arme de zone : passe par « Autre action »", arme.nom);
        }
        if raison.is_empty() && j.arme_enrayee.as_ref() == Some(arme) {
            raison = "ton arme est enrayée : débloque-la d'abord".to_string();
        }
        if raison.is_empty()
            && !arme.corps_a_corps()
            && arme.munitions.is_some()
            && j.munitions_restantes() == Some(0)
        {
            raison = "chargeur vide : recharge d'abord".to_string();
        }
        if raison.is_empty() && self.adversaires().is_empty() {
            raison = "plus personne à frapper".to_string();
        }
        Entree::grisee_ou("Attaquer…", raison, Faire::ChoisirUneCible)
    }

    fn choisir_une_cible(&mut self) -> Result<Option<Sortie>, Interrompu> {
        let (combat, j) = (self.combat(), self.joueur);
        let adversaires = self.adversaires();
        let corps_a_corps = self.j().is_some_and(|c| c.arme_en_main().corps_a_corps());
        let mut options = Vec::new();
        for &cible in &adversaires {
            let Some(c) = combat.combattant(cible) else {
                continue;
            };
            let raison = combat.raison_de_ne_pas_attaquer(j, cible);
            let mut libelle = if combat.carte.is_some() {
                let ou = if combat.position(cible).is_some() {
                    position(combat, cible, j, None)
                } else {
                    "hors de la carte".to_string()
                };
                format!("{} ({}, {ou})", c.nom(), etat_visible(c))
            } else {
                let couvert = if c.couvert != Couvert::Aucun && !corps_a_corps {
                    ", à couvert"
                } else {
                    ""
                };
                format!("{} ({}{couvert})", c.nom(), etat_visible(c))
            };
            if raison.is_none() {
                let chance = combat.chance_de_toucher(j, cible, Couvert::Aucun, A_PIED);
                libelle += &format!(" — {chance} % de toucher");
            }
            options.push(OptionChoix::grisee(libelle, raison.unwrap_or_default()));
        }
        if let Some(choix) = self.sous_menu("Qui attaques-tu ?", options)?
            && let Some(&cible) = adversaires.get(choix)
        {
            self.attaque_de(cible)?;
        }
        Ok(None)
    }

    fn attaque_de(&mut self, cible: usize) -> Result<(), Interrompu> {
        let attaquant = self.joueur;
        let auto = &mut *self.auto;
        let reactions: Option<&mut dyn Reactions> = match &mut auto.reactions {
            Some(r) => Some(r.as_mut()),
            None => None,
        };
        let resultat = executer(&mut auto.combat, attaquant, &Action::attaquer(cible), reactions);
        if self.ecran.interrompu() {
            return Err(Interrompu);
        }
        let Some(rapport) = self.essayer(resultat)?.flatten() else {
            return Ok(());
        };
        self.auto.registre.noter(attaquant, cible, &rapport);
        let combat = &self.auto.combat;
        self.ecran
            .fait(|pv| lignes_de_l_attaque(&rapport, combat, pv), "")
    }

    fn viser(&self, j: &Combattant) -> Entree {
        let arme = j.arme_en_main();
        let mut raison = raison_du_budget(j, TypeAction::Mineure);
        if raison.is_empty() && arme.corps_a_corps() {
            raison = "viser ne sert qu'avec une arme de tir".to_string();
        }
        if raison.is_empty() && j.arme_enrayee.as_ref() == Some(arme) {
            raison = "ton arme est enrayée".to_string();
        }
        if raison.is_empty() && arme.munitions.is_some() && j.munitions_restantes() == Some(0) {
            raison = "chargeur vide".to_string();
        }
        if raison.is_empty() && j.a_vise {
            raison = "tu as déjà visé ce round".to_string();
        }
        if raison.is_empty() && j.budget.utilise(TypeAction::Deplacement) != 0 {
            raison = "tu t'es déplacé ce round".to_string();
        }
        Entree::grisee_ou(
            "Viser (+20 au tir de ce round, mais tu ne pourras plus bouger)",
            raison,
            Faire::Viser,
        )
    }

    fn recharger(&self, j: &Combattant) -> Entree {
        // sans arme, ou une arme sans munitions : rien à recharger
        let Some(chargeur) = j.arme.as_ref().and_then(Arme::chargeur) else {
            return Entree::grisee_ou("Recharger", "ton arme n'a pas de chargeur", Faire::Recharger);
        };
        let restantes = j.munitions_restantes().unwrap_or(0);
        let mineure = chargeur.recharge == Recharge::Mineure;
        let mut raison = raison_du_budget(
            j,
            if mineure {
                TypeAction::Mineure
            } else {
                TypeAction::Simple
            },
        );
        if raison.is_empty() && restantes >= chargeur.capacite {
            raison = "le chargeur est plein".to_string();
        }
        Entree::grisee_ou(
            format!("Recharger ({restantes}/{})", chargeur.capacite),
            raison,
            Faire::Recharger,
        )
    }

    fn debloquer(&self, j: &Combattant) -> Entree {
        Entree::grisee_ou(
            "Débloquer ton arme enrayée",
            raison_du_budget(j, TypeAction::Mineure),
            Faire::Debloquer,
        )
    }

    // -- Changer d'arme, se mettre à couvert

    /// L'arme à ses pieds, puis celles qu'il possède. Une arme rangée au fond du sac coûte une action simple à
    /// sortir (REGLES.md 13.9).
    pub fn armes_en_reserve(&self) -> Vec<ArmeEnReserve> {
        let Some(j) = self.j() else {
            return Vec::new();
        };
        let mut armes = Vec::new();
        if let Some(lachee) = &j.arme_lachee {
            armes.push(ArmeEnReserve {
                libelle: format!("Ramasser {}", lachee.nom),
                arme: lachee.clone(),
                rangee: false,
            });
        }
        for arme in self.session.armes_du_joueur() {
            if j.arme.as_ref() == Some(&arme) || j.arme_lachee.as_ref() == Some(&arme) {
                continue;
            }
            let rangee = self.session.arme_rangee(&arme.nom);
            let sac = if rangee {
                " (rangée dans ton sac : action simple)"
            } else {
                ""
            };
            armes.push(ArmeEnReserve {
                libelle: format!("Prendre {}{sac}", arme.nom),
                arme,
                rangee,
            });
        }
        armes
    }

    fn changer_d_arme(&self, j: &Combattant) -> Entree {
        let armes = self.armes_en_reserve();
        if armes.is_empty() {
            return Entree::grisee_ou(
                "Changer d'arme…",
                "tu n'as pas d'autre arme",
                Faire::ChangerDArme(armes),
            );
        }
        let cout = |rangee: bool| {
            if rangee {
                TypeAction::Simple
            } else {
                TypeAction::Mineure
            }
        };
        if !armes.iter().any(|a| j.budget.peut(cout(a.rangee))) {
            return Entree::grisee_ou(
                "Changer d'arme…",
                raison_du_budget(j, TypeAction::Mineure),
                Faire::ChangerDArme(armes),
            );
        }
        Entree::grisee_ou("Changer d'arme…", "", Faire::ChangerDArme(armes))
    }

    fn choisir_une_arme(&mut self, armes: &[ArmeEnReserve]) -> Result<Option<Sortie>, Interrompu> {
        let Some(j) = self.j() else {
            return Ok(None);
        };
        let options: Vec<OptionChoix> = armes
            .iter()
            .map(|a| {
                let cout = if a.rangee {
                    TypeAction::Simple
                } else {
                    TypeAction::Mineure
                };
                OptionChoix::grisee(a.libelle.clone(), raison_du_budget(j, cout))
            })
            .collect();
        if let Some(choix) = self.sous_menu("Quelle arme ?", options)?
            && let Some(choisie) = armes.get(choix)
        {
            let (qui, arme, rangee) = (self.joueur, choisie.arme.clone(), choisie.rangee);
            let texte = format!("  Tu prends {} en main.", arme.nom);
            self.action(|c| c.degainer(qui, Some(arme), rangee), &texte)?;
        }
        Ok(None)
    }

    fn se_mettre_a_couvert(&self, j: &Combattant) -> Entree {
        let decor = self.combat().decor;
        let raison = if decor == Decor::Degage {
            "le décor est dégagé : il n'y a rien pour s'abriter".to_string()
        } else if j.couvert != Couvert::Aucun {
            "tu es déjà à couvert".to_string()
        } else if j.a_vise {
            "tu as visé : tu ne peux plus bouger ce round".to_string()
        } else {
            raison_du_budget(j, TypeAction::Deplacement)
        };
        let gain = match decor {
            Decor::Encombre => "−20",
            Decor::Fortifie => "−40",
            Decor::Degage => "",
        };
        Entree::grisee_ou(
            format!("Se mettre à couvert (les tireurs auront {gain})"),
            raison,
            Faire::SeMettreACouvert,
        )
    }

    fn se_deplacer(&self, j: &Combattant) -> Entree {
        let mut raison = if j.a_vise {
            "tu as visé : tu ne peux plus bouger ce round".to_string()
        } else {
            raison_du_budget(j, TypeAction::Deplacement)
        };
        if raison.is_empty() && self.destinations().is_empty() {
            raison = "aucune case utile à portée d'un déplacement".to_string();
        }
        Entree::grisee_ou("Se déplacer…", raison, Faire::ChoisirOuAller)
    }

    /// Où le menu propose d'aller (REGLES.md 7.11) : au contact ou au plus près d'un ennemi, à couvert de lui, loin de
    /// lui, près d'un allié. Chaque destination tient en un déplacement.
    pub fn destinations(&self) -> Vec<(String, Case)> {
        let (c, j) = (self.combat(), self.joueur);
        if c.carte.is_none() {
            return Vec::new();
        }
        let mut sortie: Vec<(String, Case)> = Vec::new();
        let mut ajouter = |libelle: String, vers: Option<Case>| {
            if let Some(vers) = vers
                && !sortie.iter().any(|(_, v)| *v == vers)
            {
                sortie.push((libelle, vers));
            }
        };
        let tireur = self.j().is_some_and(|x| !x.arme_en_main().corps_a_corps());
        let ecart = |a: usize, b: usize| match (c.position(a), c.position(b)) {
            (Some(pa), Some(pb)) => distance(pa, pb),
            _ => 0,
        };
        for ennemi in self
            .adversaires()
            .into_iter()
            .filter(|&e| c.position(e).is_some())
        {
            let nom = nom_de(c, ennemi);
            if let Some(contact) = deplacements::vers_le_contact(c, j, ennemi) {
                ajouter(format!("Aller au contact de {nom}"), Some(contact));
            } else if ecart(j, ennemi) > 1 {
                ajouter(
                    format!("Approcher de {nom}"),
                    deplacements::au_plus_pres(c, j, ennemi),
                );
            }
            let garder = (tireur && c.raison_de_ne_pas_attaquer(j, ennemi).is_none()).then_some(ennemi);
            let abri = deplacements::a_couvert_contre(c, j, ennemi, garder)
                .or_else(|| deplacements::a_couvert_contre(c, j, ennemi, None));
            ajouter(format!("Te mettre à couvert de {nom}"), abri);
            ajouter(
                format!("T'éloigner de {nom}"),
                deplacements::loin_de(c, j, ennemi),
            );
        }
        for &allie in &c.ordre {
            let Some(a) = c.combattant(allie) else {
                continue;
            };
            if allie == j || !du_cote_du_joueur(a) || c.position(allie).is_none() {
                continue;
            }
            if ecart(j, allie) > 1 {
                ajouter(
                    format!("Rejoindre {}", a.nom()),
                    deplacements::rejoindre(c, j, allie),
                );
            }
        }
        sortie
    }

    /// Ce que donnerait cette case : la distance et le couvert face à chaque ennemi.
    pub fn apres(&self, vers: Case) -> String {
        let c = self.combat();
        let morceaux: Vec<String> = self
            .adversaires()
            .into_iter()
            .filter_map(|e| {
                let ecart = distance(vers, c.position(e)?);
                let mot = match deplacements::abri_contre(c, vers, e) {
                    Abri::Partiel => ", à couvert",
                    Abri::Lourd => ", à couvert lourd",
                    Abri::Coupe => ", hors de sa vue",
                    Abri::Aucun => "",
                };
                let loin = if ecart == 1 {
                    "au contact".to_string()
                } else {
                    format!("à {ecart} cases")
                };
                Some(format!("{} {loin}{mot}", nom_de(c, e)))
            })
            .collect();
        morceaux.join(" ; ")
    }

    fn choisir_ou_aller(&mut self) -> Result<Option<Sortie>, Interrompu> {
        let destinations = self.destinations();
        let options: Vec<OptionChoix> = destinations
            .iter()
            .map(|(libelle, vers)| OptionChoix::possible(format!("{libelle} ({})", self.apres(*vers))))
            .collect();
        // la page numérote les destinations comme le menu
        montrer_la_carte(self.combat(), self.ecran, &destinations);
        if let Some(choix) = self.sous_menu(vue_combat::MENU_DES_DESTINATIONS, options)?
            && let Some(&(_, vers)) = destinations.get(choix)
        {
            let texte = format!("  Tu te déplaces : {}.", self.apres(vers));
            let j = self.joueur;
            self.action(|c| c.deplacer(j, Some(vers)).map(|_| ()), &texte)?;
        }
        Ok(None)
    }

    // -- Lancer un sort, stabiliser

    /// Les sorts du joueur qui visent une cible : ni zone, ni utilitaire (ceux-là, c'est « Autre action »).
    pub fn sorts_a_une_cible(&self) -> Vec<Sort> {
        self.session
            .sorts_connus()
            .into_iter()
            .filter(|s| !s.a(ProprieteSort::Zone) && s.effet != Effet::Utilitaire)
            .collect()
    }

    fn lancer_un_sort(&self, j: &Combattant) -> Entree {
        let mut raison = raison_du_budget(j, TypeAction::Simple);
        if raison.is_empty() && self.sorts_a_une_cible().is_empty() {
            raison = "aucun de tes sorts ne vise une cible".to_string();
        }
        Entree::grisee_ou("Lancer un sort…", raison, Faire::ChoisirUnSort)
    }

    fn choisir_un_sort(&mut self) -> Result<Option<Sortie>, Interrompu> {
        let sorts = self.sorts_a_une_cible();
        let pm = self
            .j()
            .and_then(|c| c.fiche.personnage())
            .map_or(0, |p| p.borrow().pm);
        let options: Vec<OptionChoix> = sorts
            .iter()
            .map(|s| {
                OptionChoix::possible(format!(
                    "{} ({}, {}, coût {}, tu as {pm} PM)",
                    s.nom,
                    s.effet.valeur(),
                    s.puissance.valeur(),
                    s.cout()
                ))
            })
            .collect();
        let Some(sort) = self
            .sous_menu("Quel sort ?", options)?
            .and_then(|choix| sorts.get(choix))
        else {
            return Ok(None);
        };
        let (combat, j) = (self.combat(), self.joueur);
        let cibles: Vec<usize> = if sort.effet.nocif() {
            self.adversaires()
        } else {
            combat
                .ordre
                .iter()
                .copied()
                .filter(|&c| {
                    combat
                        .combattant(c)
                        .is_some_and(|x| du_cote_du_joueur(x) && x.conscient())
                })
                .collect()
        };
        let options: Vec<OptionChoix> = cibles
            .iter()
            .filter_map(|&c| {
                let x = combat.combattant(c)?;
                let libelle = if c == j {
                    "Toi".to_string()
                } else {
                    format!("{} ({})", x.nom(), etat_chiffre(x, self.ecran.pv_exacts))
                };
                Some(OptionChoix::grisee(
                    libelle,
                    combat.raison_de_ne_pas_lancer(j, c).unwrap_or_default(),
                ))
            })
            .collect();
        if let Some(choix) = self.sous_menu(&format!("{} : sur qui ?", sort.nom), options)?
            && let Some(&cible) = cibles.get(choix)
        {
            self.sort_sur(sort, cible)?;
        }
        Ok(None)
    }

    fn sort_sur(&mut self, sort: &Sort, cible: usize) -> Result<(), Interrompu> {
        let j = self.joueur;
        let couvert = if sort.effet == Effet::Attaque {
            self.combat().couvert_du_sort(j, cible)
        } else {
            Couvert::Aucun
        };
        let (moment, horreur) = (self.session.moment(), self.session.genre() == "Horreur");
        let resultat = magie::lancer(
            Scene::Combat(&mut self.auto.combat),
            j,
            sort,
            &[cible],
            couvert,
            Some(moment),
            horreur,
        )
        .map_err(|e| ActionImpossible(e.0));
        let Some(rapport) = self.essayer(resultat)? else {
            return Ok(());
        };
        for sur in &rapport.cibles {
            if let Some(attaque) = &sur.attaque {
                self.auto.registre.noter(j, cible, attaque);
            }
        }
        let combat = &self.auto.combat;
        self.ecran.fait(|pv| lignes_du_sort(&rapport, combat, pv), "")
    }

    fn stabiliser(&self, j: &Combattant) -> Entree {
        let combat = self.combat();
        let mut raison = raison_du_budget(j, TypeAction::Simple);
        let mourants: Vec<usize> = combat
            .ordre
            .iter()
            .copied()
            .filter(|&c| {
                combat
                    .combattant(c)
                    .is_some_and(|x| du_cote_du_joueur(x) && x.fiche.etat() == Etat::Mourant)
            })
            .collect();
        if raison.is_empty() && mourants.is_empty() {
            raison = "aucun allié n'est mourant".to_string();
        }
        Entree::grisee_ou("Stabiliser…", raison, Faire::Stabiliser(mourants))
    }

    fn choisir_qui_stabiliser(&mut self, mourants: &[usize]) -> Result<Option<Sortie>, Interrompu> {
        let medecine = self.j().and_then(|j| j.valeur("Médecine").ok()).unwrap_or(0);
        let chance = chance_de_reussite(medecine, false);
        let options: Vec<OptionChoix> = mourants
            .iter()
            .map(|&c| {
                OptionChoix::possible(format!(
                    "{} (mourant) — {chance} % de réussir",
                    nom_de(self.combat(), c)
                ))
            })
            .collect();
        if let Some(choix) = self.sous_menu("Qui stabilises-tu ?", options)?
            && let Some(&mourant) = mourants.get(choix)
        {
            let resultat = self.auto.combat.stabiliser(self.joueur, mourant);
            if let Some(test) = self.essayer(resultat)? {
                let stabilise = if test.reussi() { " Il est stabilisé." } else { "" };
                let ligne = format!(
                    "  Tu tentes de stabiliser {} : {}.{stabilise}",
                    nom_de(self.combat(), mourant),
                    jet(&test)
                );
                self.ecran.fait(|_| vec![ligne.clone()], "")?;
            }
        }
        Ok(None)
    }

    // -- Rendre la main au MJ, fuir

    /// Le joueur écrit ce qu'il fait : le MJ le joue, pour cette action seulement. Le moteur en déduit le coût.
    fn rendre_la_main(
        &mut self,
        nature: Nature,
        cout: TypeAction,
        invite: &str,
    ) -> Result<Option<Sortie>, Interrompu> {
        let texte = self.ecran.entree(invite)?.trim().to_string();
        if texte.is_empty() {
            return Ok(None);
        }
        let resultat = self.auto.combat.agir(self.joueur, cout);
        if self.essayer(resultat)?.is_none() {
            return Ok(None);
        }
        Ok(Some(Sortie::avec_texte(nature, texte)))
    }

    fn fuir(&self, j: &Combattant) -> Entree {
        let raison = if j.a_vise {
            "tu as visé : tu ne peux plus bouger ce round"
        } else if j.budget.restants(TypeAction::Deplacement) < 2 {
            "il te faut deux déplacements : tu as déjà agi ce round"
        } else if self.adversaires().is_empty() {
            "plus personne ne te poursuit"
        } else {
            ""
        };
        Entree::grisee_ou(
            "Fuir (deux déplacements, les ennemis te poursuivent)",
            raison,
            Faire::ConfirmerLaFuite,
        )
    }

    fn confirmer_la_fuite(&mut self) -> Result<Option<Sortie>, Interrompu> {
        let poursuivants = self.adversaires();
        let noms: Vec<String> = poursuivants.iter().map(|&c| nom_de(self.combat(), c)).collect();
        let titre = format!("Tu fuis : {} te poursuivront. Tu es sûr ?", noms.join(", "));
        let options = [
            OptionChoix::possible("Oui, je fuis"),
            OptionChoix::possible("Non"),
        ];
        if self.ecran.choisir(&titre, &options)? == 1 {
            return Ok(None);
        }
        let j = self.joueur;
        for _ in 0..2 {
            let combat = &mut self.auto.combat;
            if combat.carte.is_none() {
                // le menu a vérifié les deux déplacements : le moteur ne refuse pas
                let _ = combat.deplacer(j, None);
                continue;
            }
            // le bord le plus proche (REGLES.md 7.11)
            if let Some(vers) = deplacements::vers_le_bord(combat, j) {
                let _ = combat.deplacer(j, Some(vers));
            }
        }
        Ok(Some(Sortie {
            poursuivants,
            ..Sortie::nouvelle(Nature::Fuite)
        }))
    }
}

// --- La boucle du combat -----------------------------------------------------------------------------------------

/// La boucle d'un combat à pied : les PNJ jouent seuls (selon `planificateur`, le plan du round par le LLM, ou l'IA
/// du code), le joueur par son menu. La boucle possède le combat le temps qu'il dure.
pub fn ouvrir_le_combat<'a>(
    combat: Combat,
    joueur: usize,
    ecran: &Ecran<'a>,
    planificateur: Option<Planificateur<'a>>,
) -> CombatAuto<'a> {
    let reactions = ReactionsDuJoueur::nouveau(&combat, joueur, ecran);
    let mut auto = CombatAuto::nouveau(combat).avec_reactions(reactions);
    auto.planificateur = planificateur;
    auto
}

/// Les tours des PNJ jusqu'à celui du joueur, montrés un à un, avec une courte pause entre eux.
pub fn jouer_les_pnj<'a>(
    auto: &mut CombatAuto<'a>,
    ecran: &mut Ecran<'a>,
) -> Result<Vec<RapportTour>, Interrompu> {
    montrer_la_carte(&auto.combat, ecran, &[]);
    let mut montrer = |combat: &Combat, rapport: &RapportTour| {
        if ecran.interrompu() {
            return;
        }
        let titre = format!("\n{} :", nom_de(combat, rapport.qui));
        if ecran
            .fait(|pv| lignes_du_tour(rapport, combat, pv), &titre)
            .is_err()
        {
            return;
        }
        montrer_la_carte(combat, ecran, &[]);
        if !rapport.evenements.is_empty() || rapport.moral.is_some() {
            let delai = ecran.delai;
            (ecran.pause)(delai);
        }
    };
    let rapports = auto.avancer(Some(&mut montrer));
    if ecran.interrompu() {
        return Err(Interrompu);
    }
    Ok(rapports)
}

/// Ce qui arrête [`mener_le_combat`] sans rendre de résultat.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ArretDuCombat {
    /// Le joueur a arrêté la partie.
    #[error(transparent)]
    Interrompu(#[from] Interrompu),
    /// Plus personne ne peut agir.
    #[error(transparent)]
    Impossible(#[from] ActionImpossible),
}

/// Ce que rend [`mener_le_combat`] : la fin du combat, ou une sortie qui rend la main au MJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Retour {
    Fin(Fin),
    Sortie(Sortie),
}

/// `recit(fin, combat, ecran)` : appelée juste avant chaque menu du joueur (avec [`Fin::EnCours`]) et à la fin du
/// combat, pour que le MJ raconte ce qu'`ecran.faits` a gardé depuis le dernier récit.
pub type Recit<'r, 'a> = dyn FnMut(Fin, &Combat, &mut Ecran<'a>) -> Result<(), Interrompu> + 'r;

/// Mène le combat jusqu'à sa fin ou jusqu'à ce que le MJ doive reprendre la main (parler, autre action, fuite).
/// Rappelée après le MJ, elle reprend le tour du joueur là où il en était.
pub fn mener_le_combat<'a>(
    session: &dyn SessionDuCombat,
    auto: &mut CombatAuto<'a>,
    ecran: &mut Ecran<'a>,
    mut recit: Option<&mut Recit<'_, 'a>>,
) -> Result<Retour, ArretDuCombat> {
    let mut raconter = |fin: Fin, combat: &Combat, ecran: &mut Ecran<'a>| -> Result<(), Interrompu> {
        match recit.as_mut() {
            Some(r) => r(fin, combat, ecran),
            None => Ok(()),
        }
    };
    loop {
        jouer_les_pnj(auto, ecran)?;
        let fin = auto.fin();
        if fin != Fin::EnCours {
            raconter(fin, &auto.combat, ecran)?;
            return Ok(Retour::Fin(fin));
        }
        if auto.combat.au_tour_de() != Some(session.joueur()) {
            return Err(ActionImpossible("Plus personne ne peut agir.".to_string()).into());
        }
        raconter(Fin::EnCours, &auto.combat, ecran)?;
        let sortie = TourDuJoueur::nouveau(session, auto, ecran).jouer()?;
        if ecran.interrompu() {
            return Err(Interrompu.into());
        }
        if matches!(
            sortie.nature,
            Nature::Parler | Nature::AutreAction | Nature::Fuite
        ) {
            return Ok(Retour::Sortie(sortie));
        }
        let fin = auto.fin();
        if fin != Fin::EnCours {
            // son action a fini le combat : le round ne se clôt pas
            raconter(fin, &auto.combat, ecran)?;
            return Ok(Retour::Fin(fin));
        }
        let (mourants, sauvegardes) = auto.finir_le_tour();
        let rapport = RapportTour {
            qui: session.joueur(),
            round: auto.combat.round,
            moral: None,
            evenements: Vec::new(),
            mourants,
            sauvegardes,
        };
        ecran.fait(|_| lignes_de_fin_de_tour(&rapport), "")?;
        let fin = auto.fin();
        if fin != Fin::EnCours {
            raconter(fin, &auto.combat, ecran)?;
            return Ok(Retour::Fin(fin));
        }
    }
}

/// La fin du combat, en une phrase de faits (le MJ en raconte les suites).
pub fn lignes_de_fin(fin: Fin) -> Vec<String> {
    let ligne = match fin {
        Fin::Victoire => "\nPlus aucun ennemi ne tient : le combat est fini.",
        Fin::Defaite => "\nTu ne tiens plus debout : le combat est perdu.",
        Fin::Essouffle => "\nPlus personne n'arrive à finir l'autre : le combat s'essouffle.",
        Fin::EnCours => return Vec::new(),
    };
    vec![ligne.to_string()]
}

/// Une fuite à pied ouvre une poursuite (REGLES.md 12.3) avec les ennemis encore en lice pour poursuivants : les
/// arguments de l'outil `debut_poursuite` (l'appel lui-même est celui des outils du MJ, pas encore portés).
pub fn arguments_de_la_poursuite(poursuivants: &[String], zone: &str) -> Value {
    json!({"fuyard": "joueur", "poursuivants": poursuivants, "zone": zone})
}

#[cfg(test)]
pub(crate) mod tests {
    //! Le joueur est Kaito (23 PV, Armes à distance 50, Esquive 50, Corps à corps 25, pistolet lourd Arasaka) ; le
    //! ganger a un couteau et 45 %. Les choix du joueur sont scriptés : chaque étape est le début du libellé de
    //! l'option choisie.
    //!
    //! La session des outils du MJ n'est pas encore portée : [`ouvrir_la_session`] construit le combat que la 0.3
    //! construit par `creer_pnj` puis `debut_combat`, et [`SessionDeTest`] répond pour la session.

    use std::collections::VecDeque;

    use indexmap::IndexMap;

    use super::*;
    use crate::carte_combat;
    use crate::choix::choisir_console;
    use std::collections::BTreeSet;

    use crate::combat::{FichePnj, Majeure, OptionsAttaque, OptionsCombat, Pion, RapportMoral, partager};
    use crate::combat_plan::{Nommer, PlanificateurLLM};
    use crate::des::Des;
    use crate::grille::case;
    use crate::llm::{Discuter, ErreurLLM, Options};
    use crate::personnage::DEBUTANT;
    use crate::temps::Periode;
    use crate::univers::Univers;
    use crate::univers::tests::{cyberpunk, domaines_elara, fantasy, fiche_elara, kaito};

    // --- La session et le combat de la 0.3 (tests.test_outils) -------------------------------------------------------

    /// Ce que la session de la 0.3 répond pour le menu : sans inventaire, toute l'armurerie de l'univers.
    pub(crate) struct SessionDeTest {
        pub univers: Univers,
        pub perso: Partage<Personnage>,
        /// L'identifiant de chaque combattant, par indice : « joueur », puis ceux des PNJ.
        pub ids: Vec<String>,
    }

    impl SessionDuCombat for SessionDeTest {
        fn joueur(&self) -> usize {
            0
        }

        fn a_la_magie(&self) -> bool {
            self.univers.magie_active && !self.univers.domaines.is_empty()
        }

        fn sorts_connus(&self) -> Vec<Sort> {
            if !self.a_la_magie() {
                return Vec::new();
            }
            let domaines = self.perso.borrow().domaines.clone();
            self.univers
                .sorts_connus(&domaines)
                .unwrap()
                .into_iter()
                .cloned()
                .collect()
        }

        fn armes_du_joueur(&self) -> Vec<Arme> {
            self.univers.armes.clone()
        }

        fn arme_rangee(&self, _nom: &str) -> bool {
            false
        }

        fn moment(&self) -> Moment {
            Moment::new(1, Periode::Matin)
        }

        fn genre(&self) -> &str {
            &self.univers.genre
        }
    }

    impl Nommer for SessionDeTest {
        fn identifiant(&self, _combat: &Combat, qui: usize) -> Option<String> {
            self.ids.get(qui).cloned()
        }
    }

    /// Un PNJ créé par `creer_pnj` (sans monde : le profil donné tel quel).
    #[derive(Debug, Clone)]
    pub(crate) struct Pnj {
        pub id: &'static str,
        pub nom: &'static str,
        pub camp: &'static str,
        pub combat: i32,
        pub pv: i32,
        pub arme: &'static str,
        pub dexterite: i32,
        pub caractere: &'static str,
    }

    impl Pnj {
        /// Le ganger de `tests.test_outils` : 45 %, 10 PV, un couteau, Dextérité 55.
        pub(crate) fn ganger() -> Self {
            Self {
                id: "ganger",
                nom: "Ganger",
                camp: "ennemis",
                combat: 45,
                pv: 10,
                arme: "Couteau",
                dexterite: 55,
                caractere: "",
            }
        }

        pub(crate) fn nomme(id: &'static str, nom: &'static str) -> Self {
            Self {
                id,
                nom,
                ..Self::ganger()
            }
        }

        pub(crate) fn dexterite(self, dexterite: i32) -> Self {
            Self { dexterite, ..self }
        }

        pub(crate) fn arme(self, arme: &'static str) -> Self {
            Self { arme, ..self }
        }

        pub(crate) fn caractere(self, caractere: &'static str) -> Self {
            Self { caractere, ..self }
        }
    }

    /// Les arguments de `debut_combat` : le décor, le lieu (une carte, si le code mène le combat), qui est surpris.
    #[derive(Debug, Clone)]
    pub(crate) struct Debut {
        pub decor: Decor,
        pub lieu: Option<&'static str>,
        pub surpris: &'static str,
    }

    impl Default for Debut {
        fn default() -> Self {
            Self {
                decor: Decor::Encombre,
                lieu: None,
                surpris: "personne",
            }
        }
    }

    impl Debut {
        pub(crate) fn sur_carte(lieu: &'static str) -> Self {
            Self {
                lieu: Some(lieu),
                ..Self::default()
            }
        }
    }

    /// La session de la 0.3 et son combat : le joueur (son arme en main, son armure), les PNJ, puis `debut_combat`
    /// (tour par tour, et la carte dessinée avec les dés des cartes, `Des(7)`, si le code mène le combat).
    pub(crate) fn ouvrir_la_session(
        univers: Univers,
        perso: Personnage,
        (arme, armure): (&str, &str),
        des: Des,
        pnj: &[Pnj],
        debut: &Debut,
    ) -> (SessionDeTest, Combat) {
        let perso = partager(perso);
        let joueur = Combattant::nouveau(
            Rc::clone(&perso),
            "joueur",
            Some(univers.arme(arme).unwrap().clone()),
            Some(univers.armure(armure).unwrap().clone()),
        );
        let mut combattants = vec![joueur];
        let mut ids = vec!["joueur".to_string()];
        for p in pnj {
            let fiche = FichePnj {
                dexterite: p.dexterite,
                ..FichePnj::nouvelle(p.nom, p.combat, p.pv)
            };
            let mut c = Combattant::nouveau(fiche, p.camp, Some(univers.arme(p.arme).unwrap().clone()), None);
            c.caractere = p.caractere.to_string();
            combattants.push(c);
            ids.push(p.id.to_string());
        }
        let surpris: Vec<usize> = match debut.surpris {
            "joueur" => vec![0],
            "ennemis" => (0..combattants.len())
                .filter(|&i| combattants[i].camp == "ennemis")
                .collect(),
            _ => Vec::new(),
        };
        let pions: Vec<(Pion, bool)> = combattants
            .iter()
            .enumerate()
            .map(|(i, c)| (Pion::nouveau(i, c.nom()), c.camp == "ennemis"))
            .collect();
        let options = OptionsCombat {
            curseur: univers.curseur,
            surpris,
            tour_par_tour: true,
            decor: debut.decor,
            carte: None,
        };
        let mut combat = Combat::nouveau(des, combattants, options);
        if let Some(lieu) = debut.lieu {
            let joueurs: Vec<Pion> = pions.iter().filter(|p| !p.1).map(|p| p.0.clone()).collect();
            let ennemis: Vec<Pion> = pions.iter().filter(|p| p.1).map(|p| p.0.clone()).collect();
            let mut des_des_cartes = Des::avec_graine(7);
            let embuscade = debut.surpris != "personne";
            combat.carte = Some(
                carte_combat::ouvrir(
                    lieu,
                    debut.decor,
                    &mut des_des_cartes,
                    &joueurs,
                    &ennemis,
                    embuscade,
                )
                .unwrap(),
            );
        }
        (SessionDeTest { univers, perso, ids }, combat)
    }

    /// Kaito à Néo-Tokyo, son pistolet lourd Arasaka et sa veste renforcée (`session` de `tests.test_outils`).
    pub(crate) fn session_kaito(des: Des, pnj: &[Pnj], debut: &Debut) -> (SessionDeTest, Combat) {
        let univers = cyberpunk();
        let perso = kaito(&univers);
        ouvrir_la_session(
            univers,
            perso,
            ("Pistolet lourd Arasaka", "Veste renforcée"),
            des,
            pnj,
            debut,
        )
    }

    /// Elara, la mage de Fantasy, sa dague et son cuir (`session_fantasy` de `tests.test_magie`).
    pub(crate) fn session_elara(des: Des, pnj: &[Pnj], debut: &Debut) -> (SessionDeTest, Combat) {
        let univers = fantasy();
        let perso = univers
            .creer_personnage("Mage", &domaines_elara(), DEBUTANT, &fiche_elara())
            .unwrap();
        ouvrir_la_session(univers, perso, ("Dague", "Cuir"), des, pnj, debut)
    }

    // --- Le joueur scripté (Script de tests.test_combat_joueur) --------------------------------------------------------

    /// Les choix du joueur : une liste d'étapes, chacune le début du libellé de l'option à prendre.
    #[derive(Debug, Default)]
    pub(crate) struct Script {
        etapes: VecDeque<String>,
        saisies: VecDeque<String>,
        pub vues: Vec<(String, Vec<OptionChoix>)>,
        pub lignes: Vec<String>,
        /// Les cartes publiées.
        pub cartes: Vec<Option<Value>>,
    }

    impl Script {
        pub(crate) fn new(etapes: &[&str]) -> Self {
            Self::avec_saisies(etapes, &[])
        }

        pub(crate) fn avec_saisies(etapes: &[&str], saisies: &[&str]) -> Self {
            Self {
                etapes: etapes.iter().map(|e| e.to_string()).collect(),
                saisies: saisies.iter().map(|s| s.to_string()).collect(),
                ..Self::default()
            }
        }
    }

    impl Console for Script {
        fn entree(&mut self, _invite: &str) -> Result<String, Interrompu> {
            Ok(self.saisies.pop_front().expect("plus de saisie"))
        }

        fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
            self.lignes.push(texte.to_string());
            Ok(())
        }

        fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
            self.vues.push((titre.to_string(), options.to_vec()));
            let libelles: Vec<&str> = options.iter().map(|o| o.libelle.as_str()).collect();
            let etape = self.etapes.pop_front().unwrap_or_else(|| {
                panic!("Le script n'a plus d'étape, et on demande : {titre} {libelles:?}")
            });
            for (indice, option) in options.iter().enumerate() {
                if option.libelle.starts_with(&etape) {
                    assert!(
                        option.active(),
                        "« {} » est grisée : {}",
                        option.libelle,
                        option.raison
                    );
                    return Ok(indice);
                }
            }
            panic!("Pas d'option « {etape} » dans {libelles:?}");
        }

        fn poser_le_combat(&mut self, vue: Option<Value>) {
            self.cartes.push(vue);
        }
    }

    /// Une session, sa boucle de combat, et l'écran du joueur scripté.
    pub(crate) struct Banc {
        pub session: SessionDeTest,
        pub auto: CombatAuto<'static>,
        pub ecran: Ecran<'static>,
        pub script: Rc<RefCell<Script>>,
        pub pauses: Rc<RefCell<Vec<f64>>>,
    }

    impl Banc {
        pub(crate) fn nouveau(
            (session, combat): (SessionDeTest, Combat),
            script: Script,
            reglages: impl FnOnce(&mut Ecran<'static>),
        ) -> Self {
            let script = Rc::new(RefCell::new(script));
            let mut ecran = Ecran::nouveau(script.clone());
            let pauses = Rc::new(RefCell::new(Vec::new()));
            let notees = Rc::clone(&pauses);
            ecran.pause = Box::new(move |d| notees.borrow_mut().push(d));
            reglages(&mut ecran);
            let auto = ouvrir_le_combat(combat, 0, &ecran, None);
            Self {
                session,
                auto,
                ecran,
                script,
                pauses,
            }
        }

        pub(crate) fn tour(&mut self) -> TourDuJoueur<'_, 'static> {
            TourDuJoueur::nouveau(&self.session, &mut self.auto, &mut self.ecran)
        }

        pub(crate) fn c(&self, i: usize) -> &Combattant {
            &self.auto.combat.combattants[i]
        }

        pub(crate) fn c_mut(&mut self, i: usize) -> &mut Combattant {
            &mut self.auto.combat.combattants[i]
        }

        pub(crate) fn texte(&self) -> String {
            self.script.borrow().lignes.join("\n")
        }

        pub(crate) fn vues(&self) -> Vec<(String, Vec<OptionChoix>)> {
            self.script.borrow().vues.clone()
        }

        /// Le menu, par le début du libellé de chaque entrée (`menu_de` de la 0.3).
        pub(crate) fn menu(&mut self) -> IndexMap<String, Entree> {
            self.tour()
                .entrees()
                .into_iter()
                .map(|e| {
                    let cle = e.option.libelle.split(" (").next().unwrap_or_default();
                    (cle.trim_end_matches('…').to_string(), e)
                })
                .collect()
        }

        /// Choisit cette entrée du menu.
        pub(crate) fn faire(&mut self, cle: &str) -> Option<Sortie> {
            let entree = self.menu()[cle].clone();
            self.tour().faire(&entree.faire.unwrap()).unwrap()
        }

        pub(crate) fn mener(&mut self) -> Result<Retour, ArretDuCombat> {
            mener_le_combat(&self.session, &mut self.auto, &mut self.ecran, None)
        }
    }

    const KAITO: usize = 0;
    const GANGER: usize = 1;

    /// Kaito contre un ganger. `rapide` : le ganger joue avant Kaito.
    fn combat_de_session(des: &[u32], rapide: bool) -> (SessionDeTest, Combat) {
        let ganger = if rapide {
            Pnj::ganger().dexterite(70)
        } else {
            Pnj::ganger()
        };
        session_kaito(Des::truques(des), &[ganger], &Debut::default())
    }

    fn banc(des: &[u32], rapide: bool, script: Script) -> Banc {
        Banc::nouveau(combat_de_session(des, rapide), script, |_| {})
    }

    fn banc_vide() -> Banc {
        banc(&[], false, Script::default())
    }

    fn libelles_du_menu(b: &mut Banc) -> Vec<String> {
        b.menu().keys().cloned().collect()
    }

    fn raison(b: &mut Banc, cle: &str) -> String {
        b.menu()[cle].option.raison.clone()
    }

    fn active(b: &mut Banc, cle: &str) -> bool {
        b.menu()[cle].option.active()
    }

    // === test_combat_joueur.py : le choix en console ===================================================================

    #[test]
    fn la_console_numerote_et_renvoie_l_indice() {
        let sortie = RefCell::new(Vec::<String>::new());
        let mut choisir = choisir_console(|_| "2".to_string(), |t| sortie.borrow_mut().push(t.to_string()));
        let options = [OptionChoix::possible("Tirer"), OptionChoix::possible("Fuir")];
        assert_eq!(choisir("Que fais-tu ?", &options), 1);
        drop(choisir);
        assert_eq!(sortie.into_inner(), ["Que fais-tu ?", "  1. Tirer", "  2. Fuir"]);
    }

    #[test]
    fn la_console_redemande_un_numero_invalide_ou_grise() {
        let sortie = RefCell::new(Vec::<String>::new());
        let reponses = RefCell::new(VecDeque::from(["x", "9", "1", "2"]));
        let mut choisir = choisir_console(
            |_| reponses.borrow_mut().pop_front().unwrap().to_string(),
            |t| sortie.borrow_mut().push(t.to_string()),
        );
        let options = [
            OptionChoix::grisee("Recharger", "le chargeur est plein"),
            OptionChoix::possible("Tirer"),
        ];
        assert_eq!(choisir("Que fais-tu ?", &options), 1);
        drop(choisir);
        let sortie = sortie.into_inner();
        assert!(sortie.contains(&"  1. Recharger  (impossible : le chargeur est plein)".to_string()));
        assert!(sortie.contains(&"Impossible : le chargeur est plein.".to_string()));
        assert_eq!(
            sortie
                .iter()
                .filter(|l| *l == "Tape un nombre entre 1 et 2.")
                .count(),
            2
        );
    }

    // === Le moteur : la défense réelle et le bonus choisi après coup =====================================================

    #[test]
    fn la_valeur_de_defense_compte_les_malus_comme_le_jet_de_defense() {
        let k = Combattant::nouveau(FichePnj::nouvelle("K", 50, 10), "joueur", None, None);
        let mut c = Combat::nouveau(Des::truques(&[]), vec![k], OptionsCombat::default());
        assert_eq!(c.valeur_de_defense(0, Defense::Esquive), Ok(50));
        c.combattants[0].defenses_ce_round = 1;
        c.combattants[0].desequilibre = true;
        assert_eq!(c.valeur_de_defense(0, Defense::Esquive), Ok(50 - 20 - 20));
    }

    #[test]
    fn la_valeur_de_defense_annoncee_est_celle_du_jet() {
        let (_, mut c) = combat_de_session(&[90, 60], true);
        c.combattants[KAITO].defenses_ce_round = 1;
        let annoncee = c.valeur_de_defense(KAITO, Defense::Esquive).unwrap();
        let options = OptionsAttaque {
            defense: Some(Defense::Esquive),
            ..OptionsAttaque::default()
        };
        let rapport = c.attaquer(GANGER, KAITO, options).unwrap();
        assert_eq!(rapport.defense.unwrap().valeur, annoncee);
    }

    #[test]
    fn le_bonus_de_majeure_peut_se_choisir_apres_le_jet() {
        // Kaito touche en majeure (20 ≤ 25), 1d10 = 3 : pas de blessure grave
        let (_, mut c) = combat_de_session(&[20, 3], false);
        let mut vus = Vec::new();
        let mut choix = |_: &Combattant, _: &Combattant, options: &[BonusMajeure]| {
            vus.push(options.to_vec());
            BonusMajeure::Desarmer
        };
        let options = OptionsAttaque {
            bonus_majeure: Majeure::Choix(&mut choix),
            ..OptionsAttaque::default()
        };
        let rapport = c.attaquer(KAITO, GANGER, options).unwrap();
        assert_eq!(
            vus,
            [vec![BonusMajeure::DeSupplementaire, BonusMajeure::Desarmer]]
        );
        assert!(c.combattants[GANGER].arme.is_none());
        assert!(rapport.effets.iter().any(|e| e.contains("désarmé")));
    }

    #[test]
    fn sans_vrai_choix_le_bonus_de_majeure_n_est_pas_demande() {
        // le ganger est désarmé d'avance : seul « +1 dé » reste
        let (_, mut c) = combat_de_session(&[20, 2, 1], false);
        c.combattants[GANGER].arme = None;
        let mut appels = 0;
        let mut choix = |_: &Combattant, _: &Combattant, _: &[BonusMajeure]| {
            appels += 1;
            BonusMajeure::DeSupplementaire
        };
        let options = OptionsAttaque {
            bonus_majeure: Majeure::Choix(&mut choix),
            ..OptionsAttaque::default()
        };
        c.attaquer(KAITO, GANGER, options).unwrap();
        assert_eq!(appels, 0);
    }

    // === L'écran =========================================================================================================

    type Changement = fn(&mut Combattant);

    #[test]
    fn l_etat_visible_d_un_ennemi() {
        let cas: [(Changement, &str); 5] = [
            (|_| {}, "indemne"),
            (|g| g.fiche.set_pv(5), "blessé"),
            (
                |g| {
                    g.fiche.set_pv(5);
                    g.fiche.set_blessure_grave(true);
                },
                "gravement blessé",
            ),
            (|g| g.fiche.set_etat(Etat::Inconscient), "à terre"),
            (|g| g.fiche.set_etat(Etat::Mourant), "à terre"),
        ];
        for (changement, attendu) in cas {
            let (_, mut c) = combat_de_session(&[], false);
            changement(&mut c.combattants[GANGER]);
            assert_eq!(etat_visible(&c.combattants[GANGER]), attendu);
        }
    }

    #[test]
    fn l_etat_visible_d_un_moral_brise() {
        for (moral, attendu) in [
            (Moral::EnFuite, "en fuite"),
            (Moral::Rendu, "rendu"),
            (Moral::Parti, "parti"),
        ] {
            let (_, mut c) = combat_de_session(&[], false);
            c.combattants[GANGER].moral = moral;
            assert_eq!(etat_visible(&c.combattants[GANGER]), attendu);
        }
    }

    #[test]
    fn l_ecran_montre_l_etat_des_ennemis_et_les_pv_du_joueur() {
        let (_, mut c) = combat_de_session(&[], false);
        c.combattants[GANGER].fiche.set_pv(5);
        let texte = ecran_du_combat(&c, KAITO, false).join("\n");
        assert!(texte.contains("Round 1") && texte.contains("décor encombré"));
        assert!(texte.contains("→ Kaito (23/23 PV)") && texte.contains("Ganger (blessé)"));
        assert!(!texte.contains("5/10"));
        assert!(texte.contains("Pistolet lourd Arasaka (8/8)"));
    }

    #[test]
    fn les_pv_exacts_des_ennemis_sont_un_reglage() {
        let (_, mut c) = combat_de_session(&[], false);
        c.combattants[GANGER].fiche.set_pv(5);
        assert!(
            ecran_du_combat(&c, KAITO, true)
                .join("\n")
                .contains("Ganger (5/10 PV)")
        );
    }

    #[test]
    fn l_ecran_dit_si_le_joueur_est_a_couvert() {
        let (_, mut c) = combat_de_session(&[], false);
        c.combattants[KAITO].couvert = Couvert::Partiel;
        assert!(
            ecran_du_combat(&c, KAITO, false)
                .join("\n")
                .contains(", à couvert")
        );
    }

    #[test]
    fn le_budget_restant_se_lit() {
        let (_, mut c) = combat_de_session(&[], false);
        // chacun, seul
        assert_eq!(
            budget_restant(&c.combattants[KAITO]),
            "2 déplacements, 1 action simple, 1 action mineure"
        );
        c.deplacer(KAITO, None).unwrap();
        c.deplacer(KAITO, None).unwrap();
        assert_eq!(
            budget_restant(&c.combattants[KAITO]),
            "0 déplacement, 0 action simple, 1 action mineure"
        );
    }

    // === Le menu : légal, ou grisé avec sa raison ========================================================================

    #[test]
    fn le_menu_du_debut_de_tour() {
        let mut b = banc_vide();
        assert_eq!(
            libelles_du_menu(&mut b),
            [
                "Attaquer",
                "Viser",
                "Recharger",
                "Changer d'arme",
                "Se mettre à couvert",
                "Parler",
                "Autre action",
                "Fuir",
                "Terminer le tour"
            ]
        );
        assert!(active(&mut b, "Attaquer") && active(&mut b, "Viser") && active(&mut b, "Parler"));
        assert_eq!(raison(&mut b, "Recharger"), "le chargeur est plein");
    }

    #[test]
    fn aucun_deplacement_nu_dans_le_menu() {
        let mut b = banc_vide();
        assert!(
            !libelles_du_menu(&mut b)
                .iter()
                .any(|l| l.starts_with("Se déplacer"))
        );
    }

    #[test]
    fn attaquer_se_grise_une_fois_l_action_simple_depensee() {
        let mut b = banc_vide();
        b.auto.combat.action_simple(KAITO).unwrap();
        assert_eq!(raison(&mut b, "Attaquer"), "action simple déjà utilisée");
    }

    #[test]
    fn attaquer_se_grise_si_l_arme_est_vide_ou_enrayee() {
        let mut b = banc_vide();
        b.c_mut(KAITO)
            .munitions
            .insert("Pistolet lourd Arasaka".to_string(), 0);
        assert!(raison(&mut b, "Attaquer").contains("recharge"));
        b.c_mut(KAITO)
            .munitions
            .insert("Pistolet lourd Arasaka".to_string(), 8);
        let arme = b.c(KAITO).arme.clone();
        b.c_mut(KAITO).arme_enrayee = arme;
        let menu = b.menu();
        assert!(menu["Attaquer"].option.raison.contains("enrayée"));
        assert!(menu.contains_key("Débloquer ton arme enrayée"));
    }

    #[test]
    fn se_mettre_a_couvert_depend_du_decor_et_de_l_etat() {
        let mut b = banc_vide();
        assert!(active(&mut b, "Se mettre à couvert"));
        b.c_mut(KAITO).couvert = Couvert::Partiel;
        assert_eq!(raison(&mut b, "Se mettre à couvert"), "tu es déjà à couvert");
        b.c_mut(KAITO).couvert = Couvert::Aucun;
        b.auto.combat.decor = Decor::Degage;
        assert!(raison(&mut b, "Se mettre à couvert").contains("dégagé"));
    }

    #[test]
    fn viser_se_grise_apres_un_deplacement_et_au_corps_a_corps() {
        let mut b = banc_vide();
        b.auto.combat.deplacer(KAITO, None).unwrap();
        assert_eq!(raison(&mut b, "Viser"), "tu t'es déplacé ce round");
        b.c_mut(KAITO).budget = crate::combat::BudgetRound::nouveau();
        b.c_mut(KAITO).arme = None;
        assert!(raison(&mut b, "Viser").contains("arme de tir"));
    }

    #[test]
    fn fuir_veut_deux_deplacements() {
        let mut b = banc_vide();
        b.auto.combat.action_simple(KAITO).unwrap();
        assert!(raison(&mut b, "Fuir").contains("deux déplacements"));
    }

    #[test]
    fn changer_d_arme_liste_les_armes_possedees() {
        let mut b = banc(&[], false, Script::new(&["Retour"]));
        assert_eq!(b.faire("Changer d'arme"), None);
        let vues = b.vues();
        assert!(vues[0].1.iter().any(|o| o.libelle == "Prendre Couteau"));
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Mineure), 0);
    }

    // === Attaquer ========================================================================================================

    #[test]
    fn le_sous_menu_des_cibles_donne_la_chance_de_toucher() {
        let mut b = banc(&[], false, Script::new(&["Retour"]));
        assert_eq!(b.faire("Attaquer"), None);
        let (titre, options) = b.vues().remove(0);
        let chance = b
            .auto
            .combat
            .chance_de_toucher(KAITO, GANGER, Couvert::Aucun, A_PIED);
        assert_eq!(titre, "Qui attaques-tu ?");
        assert_eq!(
            options[0].libelle,
            format!("Ganger (indemne) — {chance} % de toucher")
        );
        assert_eq!(options.last().unwrap().libelle, "Retour");
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Simple), 0);
    }

    #[test]
    fn attaquer_fait_tirer_le_moteur_et_raconte_sans_les_pv_de_l_ennemi() {
        // touche (30 ≤ 50), 1d10 = 6 (+1 de l'Arasaka), Constitution réussie
        let mut b = banc(&[30, 6, 10], false, Script::new(&["Ganger"]));
        assert_eq!(b.faire("Attaquer"), None);
        assert_eq!(b.c(GANGER).fiche.pv(), 3);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Simple), 1);
        let texte = b.texte();
        assert!(texte.contains("Kaito attaque Ganger : 30 pour 50 : réussite"));
        assert!(texte.contains("Ganger est touché") && !texte.contains("PV 10"));
    }

    #[test]
    fn les_pv_de_l_ennemi_s_affichent_si_le_joueur_les_veut() {
        let mut b = Banc::nouveau(
            combat_de_session(&[30, 6, 10], false),
            Script::new(&["Ganger"]),
            |e| e.pv_exacts = true,
        );
        b.faire("Attaquer");
        assert!(b.texte().contains("PV 10 → 3"));
    }

    #[test]
    fn un_ennemi_touche_garde_son_rang_dans_le_registre() {
        let mut b = banc(&[90], false, Script::new(&["Ganger"]));
        b.faire("Attaquer");
        assert_eq!(b.auto.registre.attaquants[&GANGER], BTreeSet::from([KAITO]));
    }

    #[test]
    fn un_refus_du_moteur_se_lit_et_le_tour_continue() {
        let mut b = banc(&[], false, Script::new(&["Ganger"]));
        let entree = b.menu()["Attaquer"].clone();
        // le menu a été construit avant : le moteur refuse
        b.c_mut(KAITO)
            .munitions
            .insert("Pistolet lourd Arasaka".to_string(), 0);
        assert_eq!(b.tour().faire(&entree.faire.unwrap()), Ok(None));
        assert!(b.texte().contains("Impossible : L'arme de Kaito est vide"));
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Simple), 0);
    }

    // === Les autres actions ==============================================================================================

    #[test]
    fn viser_puis_le_bonus_de_visee_compte_au_tir_suivant() {
        let mut b = banc(&[90], false, Script::new(&["Viser"]));
        b.faire("Viser");
        assert!(b.c(KAITO).vise && b.texte().contains("Tu prends le temps de viser."));
        assert!(
            b.auto
                .combat
                .chance_de_toucher(KAITO, GANGER, Couvert::Aucun, A_PIED)
                > 50
        );
    }

    #[test]
    fn se_mettre_a_couvert_coute_un_deplacement() {
        let mut b = banc_vide();
        b.faire("Se mettre à couvert");
        assert_eq!(b.c(KAITO).couvert, Couvert::Partiel);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Deplacement), 1);
    }

    #[test]
    fn recharger_remplit_le_chargeur() {
        let mut b = banc_vide();
        b.c_mut(KAITO)
            .munitions
            .insert("Pistolet lourd Arasaka".to_string(), 2);
        b.faire("Recharger");
        assert_eq!(b.c(KAITO).munitions_restantes(), Some(8));
    }

    #[test]
    fn changer_d_arme_prend_l_arme_choisie_pour_une_action_mineure() {
        let mut b = banc(&[], false, Script::new(&["Ramasser"]));
        b.c_mut(KAITO).arme_lachee = b.c(KAITO).arme.clone();
        b.c_mut(KAITO).arme = None;
        b.faire("Changer d'arme");
        assert_eq!(b.c(KAITO).arme.as_ref().unwrap().nom, "Pistolet lourd Arasaka");
        assert!(b.c(KAITO).arme_lachee.is_none());
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Mineure), 1);
    }

    #[test]
    fn parler_rend_la_main_au_mj_pour_une_action_mineure() {
        let script = Script::avec_saisies(&[], &["Posez vos armes, on peut en parler."]);
        let mut b = banc(&[], false, script);
        assert_eq!(
            b.faire("Parler"),
            Some(Sortie::avec_texte(
                Nature::Parler,
                "Posez vos armes, on peut en parler."
            ))
        );
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Mineure), 1);
    }

    #[test]
    fn autre_action_coute_une_action_simple() {
        let mut b = banc(
            &[],
            false,
            Script::avec_saisies(&[], &["Je renverse la benne sur eux."]),
        );
        assert_eq!(
            b.faire("Autre action"),
            Some(Sortie::avec_texte(
                Nature::AutreAction,
                "Je renverse la benne sur eux."
            ))
        );
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Simple), 1);
    }

    #[test]
    fn un_texte_vide_annule_l_action_sans_la_depenser() {
        let mut b = banc(&[], false, Script::avec_saisies(&[], &["  "]));
        assert_eq!(b.faire("Parler"), None);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Mineure), 0);
    }

    #[test]
    fn fuir_confirme_deplace_deux_fois_et_donne_les_poursuivants() {
        let mut b = banc(&[], false, Script::new(&["Oui"]));
        let sortie = b.faire("Fuir").unwrap();
        assert!(sortie.nature == Nature::Fuite && sortie.poursuivants == [GANGER]);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Deplacement), 2);
        assert!(b.vues()[0].0.contains("te poursuivront"));
    }

    #[test]
    fn fuir_refuse_ne_depense_rien() {
        let mut b = banc(&[], false, Script::new(&["Non"]));
        assert_eq!(b.faire("Fuir"), None);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Deplacement), 0);
    }

    #[test]
    fn la_fuite_donne_les_arguments_de_la_poursuite() {
        // La part du module de `test_la_fuite_ouvre_une_poursuite_avec_les_ennemis_pour_poursuivants` : l'appel de
        // `debut_poursuite` est celui des outils du MJ, pas encore portés.
        assert_eq!(
            arguments_de_la_poursuite(&["ganger".to_string()], "Centre-ville"),
            json!({"fuyard": "joueur", "poursuivants": ["ganger"], "zone": "Centre-ville"})
        );
    }

    #[test]
    fn stabiliser_n_apparait_qu_avec_un_allie_et_se_grise_sans_mourant() {
        let mut b = banc_vide();
        assert!(!b.menu().contains_key("Stabiliser"));
        let allie = Combattant::nouveau(FichePnj::nouvelle("Allié", 40, 10), "allies", None, None);
        let i = b.auto.combat.rejoindre(allie).unwrap();
        assert_eq!(raison(&mut b, "Stabiliser"), "aucun allié n'est mourant");
        b.c_mut(i).fiche.set_etat(Etat::Mourant);
        assert!(active(&mut b, "Stabiliser"));
    }

    #[test]
    fn stabiliser_un_allie_mourant() {
        // Médecine réussie (un 01 réussit toujours)
        let mut b = banc(&[1], false, Script::new(&["Allié"]));
        let fiche = FichePnj {
            pv: 0,
            etat: Etat::Mourant,
            ..FichePnj::nouvelle("Allié", 40, 10)
        };
        let i = b
            .auto
            .combat
            .rejoindre(Combattant::nouveau(fiche, "allies", None, None))
            .unwrap();
        b.faire("Stabiliser");
        assert_eq!(b.c(i).fiche.etat(), Etat::Stable);
        assert!(b.texte().contains("stabilisé"));
    }

    // === Les sorts =======================================================================================================

    fn session_de_mage(des: &[u32], script: Script) -> Banc {
        // Elara joue la première
        let brigand = Pnj::ganger().arme("Dague").dexterite(15);
        Banc::nouveau(
            session_elara(Des::truques(des), &[brigand], &Debut::default()),
            script,
            |_| {},
        )
    }

    #[test]
    fn le_menu_des_sorts_ne_garde_que_les_sorts_a_une_cible() {
        let mut b = session_de_mage(&[], Script::new(&["Trait de feu", "Retour"]));
        b.faire("Lancer un sort");
        let vues = b.vues();
        let noms: Vec<&str> = vues[0]
            .1
            .iter()
            .map(|o| o.libelle.split(" (").next().unwrap())
            .collect();
        assert!(
            noms.contains(&"Trait de feu") && noms.contains(&"Peau de braise") && noms.contains(&"Brasier")
        );
        // un sort de zone reste au MJ
        assert!(!noms.contains(&"Gerbe de flammes") && !noms.contains(&"Égide"));
        // un sort utilitaire passe par « Autre action »
        assert!(!noms.contains(&"Allumer ou souffler une flamme"));
    }

    #[test]
    fn lancer_un_sort_d_attaque_sur_un_ennemi() {
        let mut b = session_de_mage(&[30, 3, 4, 10], Script::new(&["Trait de feu", "Ganger"]));
        b.faire("Lancer un sort");
        assert!(b.texte().contains("lance Trait de feu") && b.c(GANGER).fiche.pv() < 10);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Simple), 1);
    }

    #[test]
    fn sans_magie_pas_d_entree_de_sort() {
        let mut b = banc_vide();
        assert!(!b.menu().contains_key("Lancer un sort"));
    }

    // === Les réactions ===================================================================================================

    #[test]
    fn par_defaut_le_code_choisit_la_defense_du_joueur() {
        let mut b = banc(&[90, 50], true, Script::default());
        jouer_les_pnj(&mut b.auto, &mut b.ecran).unwrap();
        assert!(b.vues().is_empty()); // aucune question
        let texte = b.texte();
        assert!(texte.contains("Ganger attaque Kaito") && texte.contains("Kaito se défend"));
    }

    #[test]
    fn je_choisis_ma_defense_pose_la_question_avec_les_chances() {
        // le ganger rate ; Kaito tente sa riposte (25 %) : 40 rate
        let mut b = Banc::nouveau(
            combat_de_session(&[90, 40], true),
            Script::new(&["Riposter"]),
            |e| e.choisir_sa_defense = true,
        );
        jouer_les_pnj(&mut b.auto, &mut b.ecran).unwrap();
        let (titre, options) = b.vues().remove(0);
        assert_eq!(titre, "Ganger t'attaque. Comment réagis-tu ?");
        assert_eq!(options[0].libelle, "Esquiver (50 % de réussir)");
        assert_eq!(options[1].libelle, "Riposter (25 % de réussir)");
        assert_eq!(b.c(KAITO).defenses_ce_round, 1);
    }

    #[test]
    fn la_reaction_ne_regarde_que_les_attaques_contre_le_joueur() {
        let b = Banc::nouveau(combat_de_session(&[], false), Script::default(), |e| {
            e.choisir_sa_defense = true
        });
        let mut r = ReactionsDuJoueur::nouveau(&b.auto.combat, KAITO, &b.ecran);
        assert_eq!(r.defense(&b.auto.combat, KAITO, GANGER), None);
    }

    #[test]
    fn le_joueur_choisit_son_bonus_de_majeure_mais_pas_les_pnj() {
        let b = banc(&[], false, Script::new(&["désarmer"]));
        let mut r = ReactionsDuJoueur::nouveau(&b.auto.combat, KAITO, &b.ecran);
        let options = [BonusMajeure::DeSupplementaire, BonusMajeure::Desarmer];
        let (k, g) = (b.c(KAITO), b.c(GANGER));
        assert_eq!(r.bonus_majeure(k, g, &options), BonusMajeure::Desarmer);
        assert_eq!(r.bonus_majeure(g, k, &options), BonusMajeure::DeSupplementaire);
        assert_eq!(b.vues().len(), 1);
    }

    // === La boucle du combat =============================================================================================

    #[test]
    fn les_pnj_jouent_avant_le_joueur_et_la_boucle_s_arrete_a_son_tour() {
        let mut b = banc(&[90, 50], true, Script::default());
        let rapports = jouer_les_pnj(&mut b.auto, &mut b.ecran).unwrap();
        let qui: Vec<usize> = rapports.iter().map(|r| r.qui).collect();
        assert!(qui == [GANGER] && b.auto.combat.au_tour_de() == Some(KAITO));
        assert!(b.texte().starts_with("\nGanger :"));
    }

    #[test]
    fn la_pause_entre_les_actions_de_pnj_est_courte() {
        let mut b = banc(&[90, 50], true, Script::default());
        jouer_les_pnj(&mut b.auto, &mut b.ecran).unwrap();
        assert_eq!(*b.pauses.borrow(), [0.6]);
    }

    #[test]
    fn un_combat_gagne_par_le_joueur_se_termine_par_une_victoire() {
        // Kaito sort un 01 : critique, dégâts maximum (10 + 1) contre 10 PV
        let mut b = banc(&[1], false, Script::new(&["Attaquer", "Ganger"]));
        assert_eq!(b.mener(), Ok(Retour::Fin(Fin::Victoire)));
        assert_eq!(b.c(GANGER).fiche.etat(), Etat::Mourant);
        assert_eq!(
            lignes_de_fin(Fin::Victoire),
            ["\nPlus aucun ennemi ne tient : le combat est fini."]
        );
    }

    #[test]
    fn un_combat_perdu_se_termine_par_une_defaite() {
        let mut b = banc_vide();
        b.c_mut(KAITO).fiche.set_etat(Etat::Inconscient);
        assert_eq!(b.mener(), Ok(Retour::Fin(Fin::Defaite)));
        assert!(lignes_de_fin(Fin::Defaite)[0].contains("perdu"));
    }

    #[test]
    fn la_boucle_rend_la_main_au_mj_puis_reprend_le_tour_la_ou_il_en_etait() {
        let script = Script::avec_saisies(
            &["Parler", "Terminer", "Parler"],
            &["On peut s'arranger.", "Et maintenant ?"],
        );
        let mut b = banc(&[], false, script);
        assert_eq!(
            b.mener(),
            Ok(Retour::Sortie(Sortie::avec_texte(
                Nature::Parler,
                "On peut s'arranger."
            )))
        );
        assert_eq!(b.auto.combat.au_tour_de(), Some(KAITO));
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Mineure), 1);
        b.auto.combat.des = Des::truques(&[90, 50]); // le ganger frappe pendant la suite, et rate
        // Kaito termine son tour, le ganger joue, au round 2 il reparle
        let sortie = b.mener();
        assert_eq!(b.auto.combat.round, 2);
        assert_eq!(
            sortie,
            Ok(Retour::Sortie(Sortie::avec_texte(
                Nature::Parler,
                "Et maintenant ?"
            )))
        );
    }

    #[test]
    fn plus_rien_a_faire_termine_le_tour_tout_seul() {
        let mut b = banc_vide();
        b.auto.combat.deplacer(KAITO, None).unwrap();
        b.auto.combat.action_simple(KAITO).unwrap();
        b.auto.combat.agir(KAITO, TypeAction::Mineure).unwrap();
        assert_eq!(b.tour().jouer(), Ok(Sortie::nouvelle(Nature::FinDuTour)));
        assert!(b.texte().contains("Plus rien à faire"));
    }

    #[test]
    fn les_lignes_du_tour_disent_le_moral_d_un_ennemi_qui_craque() {
        let (_, mut c) = combat_de_session(&[99], true);
        c.combattants[GANGER].fiche.set_pv(4);
        let mut auto = CombatAuto::nouveau(c);
        let rapport = auto.jouer_le_tour().unwrap();
        let texte = lignes_du_tour(&rapport, &auto.combat, false).join("\n");
        assert!(texte.contains("est éprouvé (la moitié de ses PV)"));
        assert!(texte.contains("s'enfuit") && texte.contains("court vers la sortie"));
    }

    #[test]
    fn la_fin_du_tour_du_joueur_ne_le_dit_pas_inactif() {
        // le ganger frappe après Kaito, et rate ; au round 2, Kaito reparle
        let mut b = banc(
            &[90, 50],
            false,
            Script::avec_saisies(&["Terminer", "Parler"], &["On cause ?"]),
        );
        assert_eq!(
            b.mener(),
            Ok(Retour::Sortie(Sortie::avec_texte(Nature::Parler, "On cause ?")))
        );
        assert_eq!(b.auto.combat.round, 2);
        assert!(!b.texte().contains("Kaito ne fait rien"));
    }

    #[test]
    fn les_lignes_du_tour_disent_qu_un_pnj_choisit_de_fuir_sans_test() {
        let (_, c) = combat_de_session(&[], true);
        for (moral, attendu) in [
            (Moral::EnFuite, "choisit de s'enfuir"),
            (Moral::Rendu, "choisit de se rendre"),
        ] {
            let rapport = RapportTour {
                qui: GANGER,
                round: 1,
                moral: Some(RapportMoral {
                    qui: "Ganger".to_string(),
                    declencheurs: vec!["la moitié de ses PV".to_string()],
                    test: None,
                    moral,
                }),
                evenements: Vec::new(),
                mourants: Vec::new(),
                sauvegardes: Vec::new(),
            };
            let texte = lignes_du_tour(&rapport, &c, false).join("\n");
            assert!(texte.contains(attendu) && !texte.contains("Moral :"));
        }
    }

    // === test_combat_sur_carte.py : le joueur sur la carte (7.11) ======================================================

    /// Kaito contre un ganger sur une ruelle nue, Kaito joue le premier : Kaito en (2, 5), le ganger en (9, 5).
    pub(crate) fn partie_sur_carte(des: &[u32]) -> (SessionDeTest, Combat) {
        let (s, mut c) = session_kaito(Des::truques(des), &[Pnj::ganger()], &Debut::sur_carte("ruelle"));
        let carte = c.carte.as_mut().unwrap();
        carte.terrain.clear();
        carte.positions.insert(Pion::nouveau(KAITO, "Kaito"), case(2, 5));
        carte
            .positions
            .insert(Pion::nouveau(GANGER, "Ganger"), case(9, 5));
        (s, c)
    }

    fn banc_sur_carte(des: &[u32], script: Script) -> Banc {
        Banc::nouveau(partie_sur_carte(des), script, |_| {})
    }

    fn placer(b: &mut Banc, qui: usize, ou: Case) {
        let nom = b.c(qui).nom().to_string();
        b.auto
            .combat
            .carte
            .as_mut()
            .unwrap()
            .positions
            .insert(Pion::nouveau(qui, &nom), ou);
    }

    fn au_tour_du_ganger(b: &mut Banc) {
        b.auto.combat.actif = b.auto.combat.ordre.iter().position(|&i| i == GANGER);
    }

    #[test]
    fn sur_la_carte_le_menu_propose_se_deplacer_et_plus_se_mettre_a_couvert() {
        let mut b = banc_sur_carte(&[], Script::default());
        let libelles: Vec<String> = b.tour().entrees().into_iter().map(|e| e.option.libelle).collect();
        assert!(libelles.contains(&"Se déplacer…".to_string()));
        assert!(!libelles.iter().any(|l| l.starts_with("Se mettre à couvert")));
    }

    #[test]
    fn se_deplacer_au_contact_du_ganger() {
        let script = Script::new(&["Se déplacer", "Aller au contact de Ganger", "Terminer"]);
        let mut b = banc_sur_carte(&[], script);
        b.tour().jouer().unwrap();
        let carte = b.auto.combat.carte.as_ref().unwrap();
        let ecart = carte
            .ecart(&Pion::nouveau(KAITO, ""), &Pion::nouveau(GANGER, ""))
            .unwrap();
        assert_eq!(ecart, 1);
        assert_eq!(b.c(KAITO).budget.utilise(TypeAction::Deplacement), 1);
        assert!(b.texte().contains("Tu te déplaces : Ganger au contact"));
    }

    #[test]
    fn une_cible_hors_de_portee_est_grisee_avec_sa_raison() {
        let mut b = banc_sur_carte(&[], Script::new(&["Attaquer", "Retour", "Terminer"]));
        placer(&mut b, GANGER, case(20, 5));
        b.tour().jouer().unwrap();
        let (_, options) = b.vues().into_iter().find(|v| v.0 == "Qui attaques-tu ?").unwrap();
        let ganger = options.iter().find(|o| o.libelle.starts_with("Ganger")).unwrap();
        assert!(!ganger.active() && ganger.raison.contains("hors de portée"));
        assert!(ganger.libelle.contains("à 18 cases"));
    }

    #[test]
    fn l_ecran_donne_le_lieu_et_les_positions() {
        let (_, c) = partie_sur_carte(&[]);
        let lignes = ecran_du_combat(&c, KAITO, false);
        assert_eq!(lignes[0], "— Round 1 — ruelle (encombré) —");
        assert!(lignes.join("\n").contains("Positions : Ganger à 7 cases"));
    }

    #[test]
    fn fuir_sur_la_carte_mene_vers_le_bord() {
        let mut b = banc_sur_carte(&[], Script::new(&["Fuir", "Oui"]));
        let bord = b.auto.combat.carte.as_ref().unwrap().cases_du_bord();
        let reste = |c: Case| bord.iter().map(|&x| distance(c, x)).min().unwrap();
        let avant = reste(case(2, 5));
        let sortie = b.tour().jouer().unwrap();
        let apres = reste(b.auto.combat.position(KAITO).unwrap());
        assert!(sortie.nature == Nature::Fuite && apres < avant);
    }

    #[test]
    fn le_journal_dit_ou_mene_le_deplacement_d_un_ennemi() {
        // arrivé au contact, le ganger frappe et rate
        let mut b = banc_sur_carte(&[90, 50], Script::default());
        au_tour_du_ganger(&mut b);
        let rapport = b.auto.jouer_le_tour().unwrap();
        let lignes = lignes_du_tour(&rapport, &b.auto.combat, false);
        assert!(
            lignes
                .iter()
                .any(|l| l.contains("Ganger se déplace : le voilà au contact"))
        );
    }

    #[test]
    fn le_journal_donne_la_position_de_chaque_pas_et_pas_seulement_la_derniere() {
        let mut b = banc_sur_carte(&[90, 50], Script::default());
        // à 18 cases : deux déplacements le mènent à 12, puis à 6
        placer(&mut b, GANGER, case(20, 5));
        au_tour_du_ganger(&mut b);
        let rapport = b.auto.jouer_le_tour().unwrap();
        let lignes = lignes_du_tour(&rapport, &b.auto.combat, false);
        let pas: Vec<&String> = lignes.iter().filter(|l| l.contains("se déplace")).collect();
        assert_eq!(pas.len(), 2);
        assert!(pas[0].contains("à 12 cases") && pas[1].contains("à 6 cases"));
    }

    // === test_vue_combat.py : quand le combat publie sa carte ==========================================================

    fn cartes(b: &Banc) -> Vec<Option<Value>> {
        b.script.borrow().cartes.clone()
    }

    #[test]
    fn le_tour_du_joueur_publie_la_carte_avant_le_menu() {
        let mut b = banc_sur_carte(&[], Script::new(&["Terminer"]));
        b.tour().jouer().unwrap();
        let vues = cartes(&b);
        let derniere = vues.last().unwrap().as_ref().unwrap();
        assert!(derniere["destinations"] == json!([]) && derniere["menu"].is_null());
        assert!(
            derniere["combattants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["actif"] == true && c["camp"] == "joueur")
        );
    }

    #[test]
    fn le_menu_ou_vas_tu_numerote_ses_destinations_sur_la_carte() {
        let mut b = banc_sur_carte(&[], Script::new(&["Se déplacer", "Retour", "Terminer"]));
        b.tour().jouer().unwrap();
        let vues = cartes(&b);
        let avec = vues
            .iter()
            .flatten()
            .find(|v| v["destinations"] != json!([]))
            .unwrap();
        let (titre, options) = b
            .vues()
            .into_iter()
            .find(|v| v.0 == vue_combat::MENU_DES_DESTINATIONS)
            .unwrap();
        assert_eq!(avec["menu"], titre);
        let destinations = avec["destinations"].as_array().unwrap();
        let numeros: Vec<i64> = destinations
            .iter()
            .map(|d| d["numero"].as_i64().unwrap())
            .collect();
        // « Retour » en dernier
        assert_eq!(numeros, (1..options.len() as i64).collect::<Vec<_>>());
        for (d, option) in destinations.iter().zip(&options) {
            assert!(option.libelle.starts_with(d["libelle"].as_str().unwrap()));
        }
        let contact = destinations
            .iter()
            .find(|d| d["libelle"] == "Aller au contact de Ganger")
            .unwrap();
        let place = (
            contact["colonne"].as_i64().unwrap(),
            contact["ligne"].as_i64().unwrap(),
        );
        assert!([(8, 5), (8, 4), (8, 6), (9, 4), (9, 6)].contains(&place));
        // revenu au menu principal : plus de destinations
        assert_eq!(vues.last().unwrap().as_ref().unwrap()["destinations"], json!([]));
    }

    #[test]
    fn chaque_action_d_un_pnj_republie_la_carte() {
        // assez de dés pour ce que le ganger tente une fois arrivé
        let mut b = banc_sur_carte(&[90; 20], Script::default());
        au_tour_du_ganger(&mut b);
        jouer_les_pnj(&mut b.auto, &mut b.ecran).unwrap();
        let vues = cartes(&b);
        assert!(vues.len() >= 2);
        let derniere = vues.last().unwrap().as_ref().unwrap();
        let ganger = derniere["combattants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["nom"] == "Ganger")
            .unwrap();
        // il s'est approché
        assert_ne!((&ganger["colonne"], &ganger["ligne"]), (&json!(9), &json!(5)));
    }

    /// Une console sans page : elle ne sait pas afficher de carte (`poser_le_combat` par défaut).
    struct SansPage(Vec<String>);

    impl Console for SansPage {
        fn entree(&mut self, _invite: &str) -> Result<String, Interrompu> {
            Err(Interrompu)
        }

        fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
            self.0.push(texte.to_string());
            Ok(())
        }

        fn choisir(&mut self, _titre: &str, _options: &[OptionChoix]) -> Result<usize, Interrompu> {
            Err(Interrompu)
        }
    }

    #[test]
    fn sans_page_rien_n_est_publie() {
        // pas de page : ne fait rien, ne casse rien
        let (_, c) = partie_sur_carte(&[]);
        let console = Rc::new(RefCell::new(SansPage(Vec::new())));
        montrer_la_carte(&c, &Ecran::nouveau(console.clone()), &[]);
        assert!(console.borrow().0.is_empty());
    }

    #[test]
    fn un_combat_sans_carte_publie_none() {
        let (_, mut c) = partie_sur_carte(&[]);
        c.carte = None;
        let script = Rc::new(RefCell::new(Script::default()));
        montrer_la_carte(&c, &Ecran::nouveau(script.clone()), &[]);
        assert_eq!(script.borrow().cartes, [None]);
    }

    // === Les combats complets par le menu, comparés à la 0.3 ===========================================================

    /// Relevé avec la 0.3 : les mêmes combats (dés à graine, même politique de choix, même faux serveur du plan),
    /// joués par `combat_joueur` et `combat_plan` de Python. Une chaîne JSON par ligne : « === nom » ouvre un combat,
    /// puis « quoi: texte » (ce qui est dit, choisi, saisi, publié, raconté au MJ, demandé au LLM).
    const REFERENCE: &str = include_str!("../tests/donnees/combat_joueur/combats-par-le-menu.txt");
    const SAISIES: [&str; 3] = [
        "On se calme, on peut s'arranger.",
        "  ",
        "Je renverse la benne sur eux.",
    ];

    type Trace = Rc<RefCell<Vec<String>>>;

    /// Le joueur de la référence : le menu suit un cycle de préférences, les sous-menus tournent sur leurs options
    /// actives (hors « Retour »), la fuite se confirme. Tout ce qui est dit et montré est relevé.
    struct Politique {
        cycle: Vec<&'static str>,
        trace: Trace,
        terrain: Option<String>,
        k: usize,
        n: usize,
        s: usize,
    }

    impl Console for Politique {
        fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
            self.trace.borrow_mut().push(format!("entree: {invite}"));
            let texte = SAISIES[self.s % SAISIES.len()].to_string();
            self.s += 1;
            Ok(texte)
        }

        fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
            self.trace.borrow_mut().push(format!("dire: {texte}"));
            Ok(())
        }

        fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
            let mut ligne = format!("choisir: {titre}");
            for o in options {
                ligne += &format!(" | {}", o.libelle);
                if !o.active() {
                    ligne += &format!(" [{}]", o.raison);
                }
            }
            self.trace.borrow_mut().push(ligne);
            let actives: Vec<usize> = (0..options.len()).filter(|&i| options[i].active()).collect();
            if titre == MENU_DU_TOUR {
                for d in 0..self.cycle.len() {
                    let prefixe = self.cycle[(self.k + d) % self.cycle.len()];
                    if let Some(&i) = actives.iter().find(|&&i| options[i].libelle.starts_with(prefixe)) {
                        self.k += 1;
                        return Ok(i);
                    }
                }
                self.k += 1;
                return Ok(*actives
                    .iter()
                    .find(|&&i| options[i].libelle == "Terminer le tour")
                    .unwrap());
            }
            if titre.starts_with("Tu fuis") {
                return Ok(actives[0]);
            }
            let sans_retour: Vec<usize> = actives
                .iter()
                .copied()
                .filter(|&i| options[i].libelle != "Retour")
                .collect();
            if sans_retour.is_empty() {
                return Ok(*actives.last().unwrap());
            }
            self.n += 1;
            Ok(sans_retour[self.n % sans_retour.len()])
        }

        fn poser_le_combat(&mut self, vue: Option<Value>) {
            let Some(Value::Object(mut vue)) = vue else {
                self.trace.borrow_mut().push("carte: null".to_string());
                return;
            };
            let terrain = serde_json::to_string(&vue.shift_remove("terrain").unwrap()).unwrap();
            if self.terrain.as_ref() != Some(&terrain) {
                self.trace.borrow_mut().push(format!("terrain: {terrain}"));
                self.terrain = Some(terrain);
            }
            let n = vue["atteignables"].as_array().unwrap().len();
            vue["atteignables"] = json!(n);
            self.trace
                .borrow_mut()
                .push(format!("carte: {}", serde_json::to_string(&vue).unwrap()));
        }
    }

    /// Le faux serveur du plan de la référence : selon le numéro de l'appel, un plan valide, une panne, un plan
    /// partiel, une réponse illisible, un plan qui fait fuir.
    struct ServeurDuPlan {
        trace: Trace,
        n: Cell<usize>,
    }

    impl Discuter for ServeurDuPlan {
        fn discuter(
            &self,
            messages: &[Value],
            options: &Options<'_>,
            delai: u64,
        ) -> Result<Value, ErreurLLM> {
            let outil = &options.outils.unwrap()[0];
            {
                let mut trace = self.trace.borrow_mut();
                trace.push(format!("llm: {}", messages[1]["content"].as_str().unwrap()));
                trace.push(format!("outil: {}", serde_json::to_string(outil).unwrap()));
                trace.push(format!(
                    "options: {} {delai} {}",
                    options.budget.unwrap(),
                    options.outil_impose.unwrap()
                ));
            }
            let ids: Vec<&str> = outil["function"]["parameters"]["properties"]["plan"]["items"]["properties"]
                ["pnj"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            let n = self.n.get();
            self.n.set(n + 1);
            let plan: Vec<Value> = match n % 5 {
                1 => return Err(ErreurLLM::PasDeReponse("délai dépassé".to_string())),
                3 => {
                    return Ok(
                        json!({"choices": [{"message": {"role": "assistant", "content": "Ils attaquent."}}]}),
                    );
                }
                0 => ids
                    .iter()
                    .map(|i| json!({"pnj": i, "intention": "attaquer", "cible": "joueur"}))
                    .collect(),
                2 => ids
                    .iter()
                    .enumerate()
                    .map(|(j, i)| {
                        let intention = ["s'abriter", "viser"][j % 2];
                        json!({"pnj": i, "intention": intention, "cible": "joueur"})
                    })
                    .collect(),
                _ => ids
                    .iter()
                    .map(|i| json!({"pnj": i, "intention": "fuir"}))
                    .chain([json!({"pnj": "inconnu", "intention": "danser"})])
                    .collect(),
            };
            let arguments = json!({"plan": plan}).to_string();
            Ok(
                json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "0", "type": "function", "function": {"name": "plan_du_round", "arguments": arguments}}]}}]}),
            )
        }
    }

    struct Reference {
        nom: &'static str,
        session: (SessionDeTest, Combat),
        cycle: Vec<&'static str>,
        pv_exacts: bool,
        defense: bool,
        plan: bool,
    }

    fn reference(nom: &'static str, session: (SessionDeTest, Combat), cycle: &[&'static str]) -> Reference {
        Reference {
            nom,
            session,
            cycle: cycle.to_vec(),
            pv_exacts: false,
            defense: false,
            plan: false,
        }
    }

    fn les_combats_de_reference() -> Vec<Reference> {
        let g = Des::avec_graine;
        let ganger = Pnj::ganger;
        let tireur = || {
            Pnj::nomme("tireur", "Tireur")
                .arme("Pistolet lourd")
                .dexterite(50)
        };
        let voyou = || Pnj::nomme("voyou", "Voyou").dexterite(70);
        let rien = Debut::default();
        let carte = Debut::sur_carte;
        vec![
            reference(
                "sans carte, un ganger",
                session_kaito(g(11), &[ganger()], &rien),
                &[
                    "Attaquer",
                    "Viser",
                    "Recharger",
                    "Se mettre à couvert",
                    "Parler",
                    "Changer d'arme",
                ],
            ),
            Reference {
                pv_exacts: true,
                defense: true,
                ..reference(
                    "sans carte, deux ennemis, PV exacts et défense choisie",
                    session_kaito(g(12), &[voyou(), tireur()], &rien),
                    &[
                        "Viser",
                        "Attaquer",
                        "Autre action",
                        "Recharger",
                        "Changer d'arme",
                        "Attaquer",
                        "Fuir",
                    ],
                )
            },
            Reference {
                defense: true,
                ..reference(
                    "sans carte, décor dégagé, le ganger d'abord",
                    session_kaito(
                        g(13),
                        &[ganger().dexterite(70)],
                        &Debut {
                            decor: Decor::Degage,
                            ..Debut::default()
                        },
                    ),
                    &[
                        "Changer d'arme",
                        "Attaquer",
                        "Se mettre à couvert",
                        "Parler",
                        "Autre action",
                    ],
                )
            },
            reference(
                "carte ruelle, deux ennemis",
                session_kaito(g(14), &[ganger(), tireur()], &carte("ruelle")),
                &[
                    "Se déplacer",
                    "Attaquer",
                    "Viser",
                    "Recharger",
                    "Se déplacer",
                    "Changer d'arme",
                ],
            ),
            Reference {
                pv_exacts: true,
                ..reference(
                    "carte entrepôt fortifié, la fuite",
                    session_kaito(
                        g(15),
                        &[
                            ganger().dexterite(70),
                            Pnj::nomme("renfort", "Renfort").arme("Machette"),
                        ],
                        &Debut {
                            decor: Decor::Fortifie,
                            ..carte("entrepôt")
                        },
                    ),
                    &["Se déplacer", "Attaquer", "Fuir"],
                )
            },
            Reference {
                defense: true,
                ..reference(
                    "carte bar en embuscade",
                    session_kaito(
                        g(16),
                        &[ganger()],
                        &Debut {
                            surpris: "ennemis",
                            ..carte("bar")
                        },
                    ),
                    &["Attaquer", "Se déplacer", "Viser", "Parler", "Autre action"],
                )
            },
            reference(
                "fantasy, sorts et allié",
                session_elara(
                    g(17),
                    &[
                        Pnj {
                            pv: 14,
                            ..Pnj::nomme("brigand", "Brigand").arme("Dague").dexterite(40)
                        },
                        Pnj {
                            camp: "allies",
                            combat: 40,
                            pv: 8,
                            ..Pnj::nomme("garde", "Garde").arme("Bâton").dexterite(45)
                        },
                    ],
                    &rien,
                ),
                &[
                    "Lancer un sort",
                    "Stabiliser",
                    "Attaquer",
                    "Lancer un sort",
                    "Changer d'arme",
                ],
            ),
            Reference {
                plan: true,
                ..reference(
                    "plan du LLM, sans carte",
                    session_kaito(
                        g(18),
                        &[voyou().caractere("colérique"), tireur().caractere("peureux")],
                        &rien,
                    ),
                    &["Attaquer", "Viser", "Recharger", "Attaquer"],
                )
            },
            Reference {
                plan: true,
                ..reference(
                    "plan du LLM, carte parking",
                    session_kaito(
                        g(19),
                        &[voyou().caractere("colérique"), tireur()],
                        &carte("parking"),
                    ),
                    &["Se déplacer", "Attaquer", "Viser", "Recharger"],
                )
            },
            reference(
                "sans carte, la fuite",
                session_kaito(g(20), &[ganger()], &rien),
                &["Fuir", "Attaquer"],
            ),
            reference(
                "carte toit, la fuite",
                session_kaito(g(21), &[ganger(), tireur()], &carte("toit")),
                &["Fuir", "Viser"],
            ),
        ]
    }

    /// Joue un combat de référence par le menu, comme `jouer` du script de la 0.3, et rend tout ce qui a été relevé.
    fn jouer_la_reference(r: Reference) -> Vec<String> {
        let trace: Trace = Rc::new(RefCell::new(vec![format!("=== {}", r.nom)]));
        let (session, combat) = r.session;
        let serveur = ServeurDuPlan {
            trace: Rc::clone(&trace),
            n: Cell::new(0),
        };
        let politique = Politique {
            cycle: r.cycle,
            trace: Rc::clone(&trace),
            terrain: None,
            k: 0,
            n: 0,
            s: 0,
        };
        let mut ecran = Ecran::nouveau(Rc::new(RefCell::new(politique)));
        ecran.pv_exacts = r.pv_exacts;
        ecran.choisir_sa_defense = r.defense;
        let notees = Rc::clone(&trace);
        ecran.pause = Box::new(move |d| notees.borrow_mut().push(format!("pause: {d}")));
        let ids = session.ids.clone();
        let planificateur = r.plan.then(|| {
            Rc::new(RefCell::new(PlanificateurLLM::nouveau(
                &serveur,
                move |_: &Combat, qui: usize| ids.get(qui).cloned(),
            )))
        });
        let boucle = planificateur.clone().map(PlanificateurLLM::dans_la_boucle);
        let mut auto = ouvrir_le_combat(combat, 0, &ecran, boucle);
        let notes = Rc::clone(&trace);
        let mut recit = move |fin: Fin, _: &Combat, ecran: &mut Ecran<'_>| -> Result<(), Interrompu> {
            notes
                .borrow_mut()
                .push(format!("recit: {} | {}", fin.valeur(), ecran.faits.join("\n")));
            ecran.faits.clear();
            Ok(())
        };
        let noter = |ligne: String| trace.borrow_mut().push(ligne);
        for _ in 0..80 {
            match mener_le_combat(&session, &mut auto, &mut ecran, Some(&mut recit)) {
                Err(ArretDuCombat::Impossible(erreur)) => {
                    noter(format!("erreur: {erreur}"));
                    break;
                }
                Err(ArretDuCombat::Interrompu(_)) => panic!("le joueur scripté ne s'arrête pas"),
                Ok(Retour::Fin(fin)) => {
                    noter(format!("fin: {}", fin.valeur()));
                    for ligne in lignes_de_fin(fin) {
                        noter(format!("dire: {ligne}"));
                    }
                    break;
                }
                Ok(Retour::Sortie(sortie)) => {
                    let noms: Vec<&str> = sortie
                        .poursuivants
                        .iter()
                        .map(|&i| auto.combat.combattants[i].nom())
                        .collect();
                    noter(format!(
                        "sortie: {} | {} | {}",
                        sortie.nature.valeur(),
                        sortie.texte,
                        noms.join(", ")
                    ));
                    if sortie.nature == Nature::Fuite {
                        break;
                    }
                }
            }
        }
        noter(format!("faits: {}", ecran.faits.join("\n")));
        if let Some(p) = &planificateur {
            let p = p.borrow();
            let st = &p.stats;
            noter(format!(
                "stats: {} {} {} {} {}",
                st.appels, st.plans_valides, st.plans_partiels, st.echecs, p.pannes
            ));
        }
        let c = &auto.combat;
        let etats: Vec<String> = c
            .ordre
            .iter()
            .map(|&i| {
                let x = &c.combattants[i];
                format!(
                    "{} {} {} {}",
                    x.nom(),
                    x.fiche.pv(),
                    x.fiche.etat().valeur(),
                    x.moral.valeur()
                )
            })
            .collect();
        noter(format!("etat: round {} ; {}", c.round, etats.join(" ; ")));
        drop(auto);
        trace.take()
    }

    #[test]
    fn des_combats_entiers_par_le_menu_disent_mot_pour_mot_ce_que_dit_la_0_3() {
        let attendues: Vec<String> = REFERENCE
            .lines()
            .map(|l| serde_json::from_str::<String>(l).unwrap())
            .collect();
        let mut obtenues = Vec::new();
        for r in les_combats_de_reference() {
            obtenues.extend(jouer_la_reference(r));
        }
        for (i, (a, o)) in attendues.iter().zip(&obtenues).enumerate() {
            assert_eq!(
                o,
                a,
                "ligne {} de la référence, après :\n{}",
                i + 1,
                attendues[i.saturating_sub(3)..i].join("\n")
            );
        }
        assert_eq!(obtenues.len(), attendues.len());
    }
}
