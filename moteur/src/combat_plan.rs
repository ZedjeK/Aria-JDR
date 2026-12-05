//! Le plan du round par le LLM : l'étage 2 du combat à pied (REGLES.md 7.8).
//!
//! Une requête par round demande au LLM l'intention de chaque PNJ à jouer, dans une liste fermée, d'après son
//! caractère, son arme et son état. Le code reste patron : le moral se teste d'abord, une intention illisible ou
//! illégale (cible morte, déjà prise à deux attaquants…) retombe sur l'IA par défaut pour ce PNJ, et si le serveur
//! ne répond pas, ou trop lentement, le round se joue entièrement par l'IA. Éteint par défaut.
//!
//! Le planificateur nomme les combattants comme le MJ les connaît (« joueur », l'identifiant d'un PNJ) par le trait
//! [`Nommer`], que la session de la partie fournit.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::combat::{Combat, Couvert, Moral};
use crate::combat_auto::{Choix, Intention, Plan, Planificateur, Registre, adversaires};
use crate::combat_joueur::etat_visible;
use crate::llm::{Discuter, Options};

pub const NOM_OUTIL: &str = "plan_du_round";
/// Secondes : au-delà, le round se joue par l'IA du code.
pub const DELAI_PLAN: u64 = 25;
/// Réflexion : un choix à faire, pas un récit.
pub const BUDGET_PLAN: u32 = 256;
/// Deux rounds de suite sans plan : on cesse de demander pour ce combat.
pub const PANNES_MAX: u32 = 2;

pub const SYSTEME: &str = "Tu joues les ennemis d'un combat de jeu de rôle. Pour chaque PNJ à jouer, choisis ce qu'il veut faire ce round, dans la liste fermée de l'outil, d'après son caractère, son arme et son état. La cible est un identifiant de la liste. Fuir ou se rendre n'est permis qu'à un PNJ éprouvé. Réponds en appelant l'outil `plan_du_round` une seule fois, sans rien écrire d'autre.";

pub const DESCRIPTION: &str = "Le plan du round : une entrée par PNJ à jouer. Intentions : attaquer (une cible), viser (une cible, tireur), s'abriter (tireur, se met à couvert), fuir ou se rendre (seulement un PNJ éprouvé).";

/// Ce que le plan a donné, pour juger l'étage 2 (le mini-banc).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Statistiques {
    pub appels: u32,
    /// Tous les PNJ présents, toutes les entrées lisibles et légales.
    pub plans_valides: u32,
    /// Utilisables, mais des PNJ ou des entrées retombent sur l'IA.
    pub plans_partiels: u32,
    /// Pas de plan : serveur muet, trop lent, réponse illisible.
    pub echecs: u32,
    /// En secondes, au dixième.
    pub durees: Vec<f64>,
}

impl Statistiques {
    /// La durée médiane d'une demande (la plus haute des deux du milieu) ; 0 sans demande.
    pub fn mediane(&self) -> f64 {
        let mut ordonnees = self.durees.clone();
        ordonnees.sort_by(f64::total_cmp);
        ordonnees.get(ordonnees.len() / 2).copied().unwrap_or(0.0)
    }
}

/// Le nom d'un combattant pour le MJ : « joueur », ou l'identifiant donné au PNJ à sa création. `None` : un
/// combattant que le MJ n'a pas nommé (absent des PNJ de la session).
pub trait Nommer {
    fn identifiant(&self, combat: &Combat, qui: usize) -> Option<String>;
}

impl<F: Fn(&Combat, usize) -> Option<String>> Nommer for F {
    fn identifiant(&self, combat: &Combat, qui: usize) -> Option<String> {
        self(combat, qui)
    }
}

/// Le planificateur du LLM : un plan par round, ou rien (l'IA joue). À donner à la boucle par
/// [`PlanificateurLLM::dans_la_boucle`], qui le garde partagé pour qu'on en lise les statistiques ensuite.
pub struct PlanificateurLLM<'a> {
    pub serveur: &'a dyn Discuter,
    pub noms: Box<dyn Nommer + 'a>,
    pub budget: u32,
    pub delai: u64,
    pub pannes: u32,
    /// Ce que le serveur a répondu de travers, pour comprendre un plan raté.
    pub derniere_erreur: String,
    pub stats: Statistiques,
}

fn arrondi_au_dixieme(secondes: f64) -> f64 {
    (secondes * 10.0).round() / 10.0
}

impl<'a> PlanificateurLLM<'a> {
    /// Un planificateur qui interroge ce serveur, avec le budget et le délai du plan.
    pub fn nouveau(serveur: &'a dyn Discuter, noms: impl Nommer + 'a) -> Self {
        Self {
            serveur,
            noms: Box::new(noms),
            budget: BUDGET_PLAN,
            delai: DELAI_PLAN,
            pannes: 0,
            derniere_erreur: String::new(),
            stats: Statistiques::default(),
        }
    }

    /// Le planificateur à donner à la boucle (`CombatAuto::planificateur`), qui partage celui-ci.
    pub fn dans_la_boucle(partage: Rc<RefCell<Self>>) -> Planificateur<'a> {
        Box::new(move |combat: &Combat, registre: &Registre| {
            partage
                .try_borrow_mut()
                .ok()
                .and_then(|mut p| p.planifier(combat, registre))
        })
    }

    /// Le plan de ce round, ou `None` : l'IA joue tout le round.
    pub fn planifier(&mut self, combat: &Combat, registre: &Registre) -> Option<Plan> {
        if self.pannes >= PANNES_MAX {
            return None;
        }
        let joues: Vec<usize> = combat
            .ordre
            .iter()
            .copied()
            .filter(|&c| self.a_planifier(combat, c))
            .collect();
        // identifiant → combattant, pour chaque cible possible
        let mut cibles: IndexMap<String, usize> = IndexMap::new();
        for &c in &joues {
            for x in adversaires(combat, c) {
                if let Some(id) = self.noms.identifiant(combat, x) {
                    cibles.insert(id, x);
                }
            }
        }
        if joues.is_empty() {
            return None;
        }
        let par_id: IndexMap<String, usize> = joues
            .iter()
            .filter_map(|&c| Some((self.noms.identifiant(combat, c)?, c)))
            .collect();
        let messages = [
            json!({"role": "system", "content": SYSTEME}),
            json!({"role": "user", "content": self.situation(combat, registre, &joues, &cibles)}),
        ];
        self.stats.appels += 1;
        let debut = Instant::now();
        let outils = [Self::schema(&par_id, &cibles)];
        let options = Options {
            outils: Some(&outils),
            budget: Some(self.budget),
            outil_impose: Some(NOM_OUTIL),
            ..Options::default()
        };
        let reponse = match self.serveur.discuter(&messages, &options, self.delai) {
            Ok(reponse) => reponse,
            Err(erreur) => {
                self.derniere_erreur = erreur.to_string();
                return self.echec(debut);
            }
        };
        let entrees = Self::entrees(&reponse);
        self.stats
            .durees
            .push(arrondi_au_dixieme(debut.elapsed().as_secs_f64()));
        let Some(entrees) = entrees else {
            self.pannes += 1;
            self.stats.echecs += 1;
            return None;
        };
        let (plan, complet) = Self::lire(&entrees, combat, &par_id, &cibles);
        if plan.is_empty() {
            self.pannes += 1;
            self.stats.echecs += 1;
            return None;
        }
        self.pannes = 0;
        if complet {
            self.stats.plans_valides += 1;
        } else {
            self.stats.plans_partiels += 1;
        }
        Some(plan)
    }

    // -- Ce qu'on demande

    /// Un PNJ qui peut agir, que le MJ a nommé, et qui n'a pas déjà craqué (un fuyard court, un rendu ne joue plus).
    pub fn a_planifier(&self, combat: &Combat, c: usize) -> bool {
        combat.combattant(c).is_some_and(|x| {
            x.fiche.pnj().is_some()
                && x.drone.is_none()
                && combat.peut_agir(c)
                && x.moral == Moral::Normal
                && self.noms.identifiant(combat, c).is_some()
        })
    }

    /// Ce que le LLM lit : le round, le décor, les cibles possibles, chaque PNJ à jouer, les blessures du round
    /// précédent.
    pub fn situation(
        &self,
        combat: &Combat,
        registre: &Registre,
        joues: &[usize],
        cibles: &IndexMap<String, usize>,
    ) -> String {
        let a_couvert = |couvert: Couvert| {
            if couvert != Couvert::Aucun {
                ", à couvert"
            } else {
                ""
            }
        };
        let possibles: Vec<String> = cibles
            .iter()
            .filter_map(|(i, &x)| {
                let c = combat.combattant(x)?;
                Some(format!(
                    "{i} ({}, {}{})",
                    c.nom(),
                    etat_visible(c),
                    a_couvert(c.couvert)
                ))
            })
            .collect();
        let mut lignes = vec![
            format!("Round {}. Décor : {}.", combat.round, combat.decor.valeur()),
            format!("Cibles possibles : {}.", possibles.join(", ")),
            "PNJ à jouer :".to_string(),
        ];
        for &j in joues {
            let Some(c) = combat.combattant(j) else {
                continue;
            };
            let mut arme = c
                .arme
                .as_ref()
                .map_or_else(|| "sans arme".to_string(), |a| a.nom.clone());
            if c.arme.as_ref().is_some_and(|a| a.munitions.is_some()) {
                arme += &format!(" ({} balles)", c.munitions_restantes().unwrap_or(0));
            }
            let raisons = combat.declencheurs_de_moral(j);
            let etat = format!("{}{}", etat_visible(c), a_couvert(c.couvert));
            let eprouve = if raisons.is_empty() {
                String::new()
            } else {
                format!(" ; éprouvé ({}) : il peut fuir ou se rendre", raisons.join(" ; "))
            };
            let caractere = if c.caractere.is_empty() {
                "aucun en particulier"
            } else {
                c.caractere.as_str()
            };
            let id = self.noms.identifiant(combat, j).unwrap_or_default();
            lignes.push(format!(
                "- {id} ({}), caractère : {caractere} ; {arme} ; {etat}{eprouve}",
                c.nom()
            ));
        }
        let mut blesses: Vec<String> = registre
            .blessures_precedentes
            .iter()
            .map(|&(a, b)| {
                let nom = |i: usize| combat.combattant(i).map_or("", |c| c.nom());
                format!("{} a blessé {}", nom(a), nom(b))
            })
            .collect();
        blesses.sort();
        let precedent = if blesses.is_empty() {
            "personne n'a été blessé".to_string()
        } else {
            blesses.join(" ; ")
        };
        lignes.push(format!("Au round précédent : {precedent}."));
        lignes.join("\n")
    }

    /// L'outil `plan_du_round`, au format OpenAI : ses listes fermées sont les PNJ à jouer, les intentions et les
    /// cibles possibles. Le schéma est celui de la 0.3, clé pour clé.
    pub fn schema(par_id: &IndexMap<String, usize>, cibles: &IndexMap<String, usize>) -> Value {
        let mut pnj: Vec<&String> = par_id.keys().collect();
        pnj.sort();
        let mut possibles: Vec<&String> = cibles.keys().collect();
        possibles.sort();
        let intentions: Vec<&str> = Intention::TOUTES.iter().map(|i| i.valeur()).collect();
        let entree = json!({"type": "object", "properties": {
            "pnj": {"type": "string", "enum": pnj},
            "intention": {"type": "string", "enum": intentions},
            "cible": {"type": "string", "enum": possibles},
        }, "required": ["pnj", "intention"]});
        json!({"type": "function", "function": {"name": NOM_OUTIL, "description": DESCRIPTION, "parameters": {
            "type": "object", "properties": {"plan": {"type": "array", "items": entree}}, "required": ["plan"]}}})
    }

    // -- Ce qu'on en tire

    /// Les entrées du plan dans la réponse du serveur, ou `None` si elle n'a pas la forme attendue.
    pub fn entrees(reponse: &Value) -> Option<Vec<Value>> {
        let appel = reponse
            .get("choices")?
            .get(0)?
            .get("message")?
            .get("tool_calls")?
            .get(0)?
            .get("function")?;
        if appel.get("name")?.as_str() != Some(NOM_OUTIL) {
            return None;
        }
        let arguments = appel.get("arguments")?;
        let lus;
        let arguments = match arguments {
            Value::String(texte) => {
                lus = serde_json::from_str::<Value>(texte).ok()?;
                &lus
            }
            autre => autre,
        };
        arguments.get("plan")?.as_array().cloned()
    }

    /// Le plan légal, et s'il est complet : tous les PNJ y sont, toutes les entrées valides. Une entrée illisible,
    /// illégale ou en double est écartée : ce PNJ suit l'IA par défaut.
    pub fn lire(
        entrees: &[Value],
        combat: &Combat,
        par_id: &IndexMap<String, usize>,
        cibles: &IndexMap<String, usize>,
    ) -> (Plan, bool) {
        let mut plan = Plan::new();
        let mut complet = true;
        for entree in entrees {
            let choix = Self::choix(entree, combat, par_id, cibles);
            let pnj = entree
                .get("pnj")
                .and_then(Value::as_str)
                .and_then(|id| par_id.get(id))
                .copied();
            match (choix, pnj) {
                (Some(choix), Some(pnj)) if !plan.contains_key(&pnj) => {
                    plan.insert(pnj, choix);
                }
                _ => complet = false,
            }
        }
        let complet = complet && plan.len() == par_id.len();
        (plan, complet)
    }

    fn choix(
        entree: &Value,
        combat: &Combat,
        par_id: &IndexMap<String, usize>,
        cibles: &IndexMap<String, usize>,
    ) -> Option<Choix> {
        let pnj = *par_id.get(entree.get("pnj")?.as_str()?)?;
        let intention = Intention::depuis_valeur(entree.get("intention")?.as_str()?)?;
        if matches!(intention, Intention::Fuir | Intention::SeRendre) {
            return (!combat.declencheurs_de_moral(pnj).is_empty()).then(|| Choix::nouveau(intention, None));
        }
        if intention.veut_une_cible() {
            let cible = *cibles.get(entree.get("cible")?.as_str()?)?;
            return adversaires(combat, pnj)
                .contains(&cible)
                .then(|| Choix::nouveau(intention, Some(cible)));
        }
        Some(Choix::nouveau(intention, None))
    }

    fn echec(&mut self, debut: Instant) -> Option<Plan> {
        self.stats
            .durees
            .push(arrondi_au_dixieme(debut.elapsed().as_secs_f64()));
        self.stats.echecs += 1;
        self.pannes += 1;
        None
    }
}

#[cfg(test)]
mod tests {
    //! Sa traduction en actions, sa lecture, ses replis. Le serveur du MJ est un faux qui renvoie des réponses
    //! scriptées (un `ServeurScripte`, ou le faux serveur des tests de la 0.3 quand il faut une panne, une réponse
    //! brute ou les options de la demande) ; les dés sont truqués.

    use std::cell::RefCell;
    use std::collections::{BTreeSet, VecDeque};

    use super::*;
    use crate::combat::{Combattant, Decor, FichePnj, OptionsCombat, TypeAction};
    use crate::combat_auto::tests::{combat, couteau, fiche_ganger, ganger, ganger_avec, kaito, pistolet};
    use crate::combat_auto::{Action, CombatAuto, Fin, Geste, prochaine_action};
    use crate::combat_joueur::tests::{Debut, Pnj, session_kaito};
    use crate::des::Des;
    use crate::llm::{ErreurLLM, Replique, ServeurScripte, requete};
    use crate::personnage::Etat;

    fn decider(c: &mut Combat, qui: usize, choix: Option<Choix>) -> Option<Action> {
        prochaine_action(c, qui, &Registre::nouveau(), &BTreeSet::new(), choix)
    }

    fn decider_avec(c: &mut Combat, qui: usize, choix: Choix, registre: &Registre) -> Option<Action> {
        prochaine_action(c, qui, registre, &BTreeSet::new(), Some(choix))
    }

    fn choix(intention: Intention, cible: Option<usize>) -> Option<Choix> {
        Some(Choix::nouveau(intention, cible))
    }

    fn tireur() -> Combattant {
        ganger_avec(fiche_ganger("Ganger"), Some(pistolet()))
    }

    fn nomme(nom: &str) -> Combattant {
        ganger_avec(fiche_ganger(nom), Some(couteau()))
    }

    fn avec(fiche: FichePnj, arme: Option<crate::equipement::Arme>) -> Combattant {
        ganger_avec(fiche, arme)
    }

    fn rapide(pv: Option<i32>, arme: Option<crate::equipement::Arme>) -> Combattant {
        let base = FichePnj {
            dexterite: 70,
            ..fiche_ganger("Ganger")
        };
        let fiche = FichePnj {
            pv: pv.unwrap_or(base.pv),
            ..base
        };
        avec(fiche, arme)
    }

    fn tour_par_tour(des: &[u32], combattants: Vec<Combattant>) -> Combat {
        let options = OptionsCombat {
            tour_par_tour: true,
            ..OptionsCombat::default()
        };
        Combat::nouveau(Des::truques(des), combattants, options)
    }

    fn gestes(rapport: &crate::combat_auto::RapportTour) -> Vec<Geste> {
        rapport.evenements.iter().map(|e| e.action.geste).collect()
    }

    // === Les intentions deviennent des actions ===========================================================================

    #[test]
    fn attaquer_une_cible_choisie_sans_passer_par_le_couvert() {
        // décor encombré : l'IA seule irait d'abord à couvert
        let mut c = combat(&[], vec![kaito(), tireur()]);
        assert_eq!(decider(&mut c, 1, None), Some(Action::simple(Geste::Couvert)));
        assert_eq!(
            decider(&mut c, 1, choix(Intention::Attaquer, Some(0))),
            Some(Action::attaquer(0))
        );
    }

    #[test]
    fn l_etat_de_l_arme_passe_avant_l_intention() {
        let mut g = tireur();
        g.munitions.insert("Pistolet".to_string(), 0);
        let mut c = combat(&[], vec![kaito(), g]);
        assert_eq!(
            decider(&mut c, 1, choix(Intention::Attaquer, Some(0))),
            Some(Action::simple(Geste::Recharger))
        );
    }

    #[test]
    fn viser_puis_attaquer_pour_un_tireur() {
        let mut c = combat(&[], vec![kaito(), tireur()]);
        let viser = choix(Intention::Viser, Some(0));
        assert_eq!(decider(&mut c, 1, viser), Some(Action::simple(Geste::Viser)));
        c.viser(1).unwrap();
        assert_eq!(decider(&mut c, 1, viser), Some(Action::attaquer(0)));
    }

    #[test]
    fn viser_ne_se_joue_pas_au_corps_a_corps_l_ia_decide() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(
            decider(&mut c, 1, choix(Intention::Viser, Some(0))),
            Some(Action::attaquer(0))
        );
    }

    #[test]
    fn s_abriter_pour_un_tireur_puis_le_tour_est_fini() {
        let mut c = combat(&[], vec![kaito(), tireur()]);
        let abri = choix(Intention::SAbriter, None);
        assert_eq!(decider(&mut c, 1, abri), Some(Action::simple(Geste::Couvert)));
        c.se_mettre_a_couvert(1).unwrap();
        assert_eq!(decider(&mut c, 1, abri), None); // à l'abri : il n'attaque pas ce round
    }

    #[test]
    fn s_abriter_sans_abri_ou_au_corps_a_corps_l_ia_decide() {
        let options = OptionsCombat {
            decor: Decor::Degage,
            ..OptionsCombat::default()
        };
        let mut c = Combat::nouveau(Des::truques(&[]), vec![kaito(), tireur()], options);
        assert_eq!(
            decider(&mut c, 1, choix(Intention::SAbriter, None)),
            Some(Action::attaquer(0))
        );
        let mut c = combat(&[], vec![kaito(), ganger()]);
        assert_eq!(
            decider(&mut c, 1, choix(Intention::SAbriter, None)),
            Some(Action::attaquer(0))
        );
    }

    #[test]
    fn une_cible_tombee_ou_hors_du_camp_retombe_sur_l_ia() {
        let allie = Combattant::nouveau(
            FichePnj::nouvelle("Allié", 40, 10),
            "ennemis",
            Some(couteau()),
            None,
        );
        let mut c = combat(&[], vec![kaito(), ganger(), allie]);
        c.combattants[0].fiche.set_etat(Etat::Inconscient);
        let autre = Combattant::nouveau(
            FichePnj::nouvelle("Passant", 20, 8),
            "joueur",
            Some(couteau()),
            None,
        );
        let autre = c.rejoindre(autre).unwrap();
        // Kaito est à terre : l'IA prend l'autre
        let a = decider(&mut c, 1, choix(Intention::Attaquer, Some(0))).unwrap();
        assert_eq!(a.cible, Some(autre));
        // un allié de g n'est pas une cible
        let a = decider(&mut c, 1, choix(Intention::Attaquer, Some(2))).unwrap();
        assert_eq!(a.cible, Some(autre));
    }

    #[test]
    fn le_plafond_de_deux_attaquants_vaut_aussi_pour_le_plan() {
        let allie = Combattant::nouveau(
            FichePnj::nouvelle("Allié", 40, 10),
            "allies",
            Some(couteau()),
            None,
        );
        let mut c = combat(
            &[],
            vec![kaito(), allie, nomme("Alpha"), nomme("Bravo"), nomme("Charlie")],
        );
        let mut registre = Registre::nouveau();
        registre.attaquants.insert(0, BTreeSet::from([2, 3]));
        assert_eq!(
            decider_avec(&mut c, 4, Choix::nouveau(Intention::Attaquer, Some(0)), &registre),
            Some(Action::attaquer(1))
        );
    }

    #[test]
    fn fuir_et_se_rendre_se_jouent_par_le_moral_pas_par_une_action() {
        let mut c = combat(&[], vec![kaito(), ganger()]);
        for intention in [Intention::Fuir, Intention::SeRendre] {
            assert_eq!(
                decider(&mut c, 1, choix(intention, None)),
                Some(Action::attaquer(0))
            );
        }
    }

    // === La boucle suit le plan ==========================================================================================

    /// Une boucle dont le plan est écrit à l'avance : un par round (l'appel est compté).
    fn auto_planifie(c: Combat, plans: Vec<Option<Plan>>) -> (CombatAuto<'static>, Rc<RefCell<Vec<i32>>>) {
        let appels = Rc::new(RefCell::new(Vec::new()));
        let notes = Rc::clone(&appels);
        let mut plans: VecDeque<Option<Plan>> = plans.into();
        let auto = CombatAuto::nouveau(c).avec_planificateur(move |combat: &Combat, _: &Registre| {
            notes.borrow_mut().push(combat.round);
            plans.pop_front().flatten()
        });
        (auto, appels)
    }

    fn plan(entrees: &[(usize, Choix)]) -> Option<Plan> {
        Some(entrees.iter().copied().collect())
    }

    #[test]
    fn le_plan_se_demande_une_fois_par_round_au_premier_tour_d_un_pnj() {
        let alpha = avec(
            FichePnj {
                dexterite: 70,
                ..fiche_ganger("Alpha")
            },
            Some(couteau()),
        );
        let bravo = avec(
            FichePnj {
                dexterite: 65,
                ..fiche_ganger("Bravo")
            },
            Some(couteau()),
        );
        let c = tour_par_tour(&[90, 50, 90, 50], vec![kaito(), alpha, bravo]);
        let (mut auto, appels) = auto_planifie(c, vec![plan(&[]), plan(&[])]);
        auto.jouer_le_tour().unwrap();
        auto.jouer_le_tour().unwrap();
        assert_eq!(*appels.borrow(), [1]); // Alpha et Bravo jouent le round 1 : un seul plan
    }

    #[test]
    fn un_pnj_absent_du_plan_suit_l_ia_et_un_planificateur_muet_aussi() {
        let c = tour_par_tour(&[90, 50], vec![kaito(), rapide(None, Some(couteau()))]);
        let (mut auto, _) = auto_planifie(c, vec![None]);
        let rapport = auto.jouer_le_tour().unwrap();
        assert_eq!(gestes(&rapport), [Geste::Attaquer]);
    }

    #[test]
    fn le_plan_dirige_les_actions_du_tour() {
        let c = tour_par_tour(&[90], vec![kaito(), rapide(None, Some(pistolet()))]);
        let (mut auto, _) = auto_planifie(c, vec![plan(&[(1, Choix::nouveau(Intention::SAbriter, None))])]);
        let rapport = auto.jouer_le_tour().unwrap();
        assert_eq!(gestes(&rapport), [Geste::Couvert]);
        assert_eq!(auto.combat.combattants[1].couvert, Couvert::Partiel);
    }

    #[test]
    fn fuir_de_son_plein_gre_demande_un_declencheur_et_ne_demande_pas_de_test() {
        // sous la moitié de ses PV ; son test de moral réussit : il tenait bon
        let c = tour_par_tour(&[10], vec![kaito(), rapide(Some(4), Some(couteau()))]);
        let (mut auto, _) = auto_planifie(c, vec![plan(&[(1, Choix::nouveau(Intention::Fuir, None))])]);
        let rapport = auto.jouer_le_tour().unwrap();
        let moral = rapport.moral.as_ref().unwrap();
        assert_eq!(auto.combat.combattants[1].moral, Moral::EnFuite);
        assert!(moral.test.is_none() && moral.moral == Moral::EnFuite);
        assert_eq!(gestes(&rapport), [Geste::Fuir, Geste::Fuir]);
    }

    #[test]
    fn se_rendre_de_son_plein_gre_ne_joue_plus_de_tour() {
        let c = tour_par_tour(&[10], vec![kaito(), rapide(Some(4), Some(couteau()))]);
        let (mut auto, _) = auto_planifie(c, vec![plan(&[(1, Choix::nouveau(Intention::SeRendre, None))])]);
        let rapport = auto.jouer_le_tour().unwrap();
        assert_eq!(auto.combat.combattants[1].moral, Moral::Rendu);
        assert!(rapport.passe());
    }

    #[test]
    fn sans_declencheur_fuir_ou_se_rendre_est_ignore_et_le_pnj_se_bat() {
        // indemne, seul de son camp
        let c = tour_par_tour(&[90, 50], vec![kaito(), rapide(None, Some(couteau()))]);
        let (mut auto, _) = auto_planifie(c, vec![plan(&[(1, Choix::nouveau(Intention::Fuir, None))])]);
        let rapport = auto.jouer_le_tour().unwrap();
        assert!(auto.combat.combattants[1].moral == Moral::Normal && rapport.moral.is_none());
        assert_eq!(gestes(&rapport), [Geste::Attaquer]);
    }

    #[test]
    fn le_plan_ne_retient_jamais_un_pnj_que_le_moral_fait_craquer() {
        // le test de moral est raté
        let c = tour_par_tour(&[99], vec![kaito(), rapide(Some(4), Some(couteau()))]);
        let (mut auto, _) = auto_planifie(
            c,
            vec![plan(&[(1, Choix::nouveau(Intention::Attaquer, Some(0)))])],
        );
        let rapport = auto.jouer_le_tour().unwrap();
        assert_eq!(auto.combat.combattants[1].moral, Moral::EnFuite);
        assert!(rapport.moral.as_ref().unwrap().test.is_some());
        assert_eq!(gestes(&rapport), [Geste::Fuir, Geste::Fuir]);
    }

    // === Le planificateur du LLM =========================================================================================

    /// Ce que le faux serveur a reçu.
    struct Demande {
        messages: Vec<Value>,
        outils: Vec<Value>,
        budget: Option<u32>,
        delai: u64,
        outil_impose: Option<String>,
    }

    /// Le faux serveur de la 0.3 : renvoie les réponses scriptées (un plan, ou une erreur), et note ce qu'on lui
    /// demande.
    #[derive(Default)]
    struct Serveur {
        reponses: RefCell<VecDeque<Result<Value, ErreurLLM>>>,
        demandes: RefCell<Vec<Demande>>,
    }

    impl Serveur {
        fn new(reponses: Vec<Result<Value, ErreurLLM>>) -> Self {
            Self {
                reponses: RefCell::new(reponses.into()),
                demandes: RefCell::default(),
            }
        }
    }

    impl Discuter for Serveur {
        fn discuter(
            &self,
            messages: &[Value],
            options: &Options<'_>,
            delai: u64,
        ) -> Result<Value, ErreurLLM> {
            self.demandes.borrow_mut().push(Demande {
                messages: messages.to_vec(),
                outils: options.outils.unwrap_or_default().to_vec(),
                budget: options.budget,
                delai,
                outil_impose: options.outil_impose.map(str::to_string),
            });
            self.reponses.borrow_mut().pop_front().unwrap()
        }
    }

    fn reponse_brute(nom: &str, arguments: Value) -> Value {
        json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
            {"id": "0", "type": "function", "function": {"name": nom, "arguments": arguments}}]}}]})
    }

    /// La réponse d'un plan : ses entrées, dans les arguments de l'outil (en texte, comme le serveur les écrit).
    fn plan_de(entrees: &[Value]) -> Result<Value, ErreurLLM> {
        Ok(reponse_brute(
            NOM_OUTIL,
            json!(json!({"plan": entrees}).to_string()),
        ))
    }

    fn muet() -> Result<Value, ErreurLLM> {
        Err(ErreurLLM::PasDeReponse("muet".to_string()))
    }

    const JOUEUR: usize = 0;
    const VOYOU: usize = 1;
    const TIREUR: usize = 2;

    /// Deux ennemis (un colérique au couteau, un tireur peureux) contre Kaito, dans une session des outils.
    fn combat_planifie() -> (Vec<String>, Combat) {
        let voyou = Pnj::nomme("voyou", "Voyou").dexterite(70).caractere("colérique");
        let tireur = Pnj::nomme("tireur", "Tireur")
            .arme("Pistolet lourd")
            .dexterite(50)
            .caractere("peureux");
        let (s, c) = session_kaito(Des::truques(&[]), &[voyou, tireur], &Debut::default());
        (s.ids, c)
    }

    fn planificateur<'a>(serveur: &'a dyn Discuter, ids: &[String]) -> PlanificateurLLM<'a> {
        let ids = ids.to_vec();
        PlanificateurLLM::nouveau(serveur, move |_: &Combat, qui: usize| ids.get(qui).cloned())
    }

    fn appeler(p: &mut PlanificateurLLM<'_>, c: &Combat) -> Option<Plan> {
        p.planifier(c, &Registre::nouveau())
    }

    fn compte(p: &PlanificateurLLM<'_>) -> (u32, u32, u32, u32) {
        let s = &p.stats;
        (s.appels, s.plans_valides, s.plans_partiels, s.echecs)
    }

    fn plan_scripte(entrees: Value) -> ServeurScripte {
        ServeurScripte::new(vec![Replique::Appels(vec![(
            NOM_OUTIL.to_string(),
            json!({"plan": entrees}),
        )])])
    }

    #[test]
    fn un_plan_valide_donne_une_intention_par_pnj() {
        let (ids, c) = combat_planifie();
        let serveur = plan_scripte(json!([
            {"pnj": "voyou", "intention": "attaquer", "cible": "joueur"},
            {"pnj": "tireur", "intention": "s'abriter"},
        ]));
        let mut p = planificateur(&serveur, &ids);
        let plan = appeler(&mut p, &c).unwrap();
        let attendu: Plan = [
            (VOYOU, Choix::nouveau(Intention::Attaquer, Some(JOUEUR))),
            (TIREUR, Choix::nouveau(Intention::SAbriter, None)),
        ]
        .into_iter()
        .collect();
        assert_eq!(plan, attendu);
        assert_eq!(compte(&p), (1, 1, 0, 0));
    }

    #[test]
    fn la_demande_impose_l_outil_borne_le_delai_et_decrit_chacun() {
        let (ids, c) = combat_planifie();
        let serveur = Serveur::new(vec![plan_de(&[
            json!({"pnj": "voyou", "intention": "attaquer", "cible": "joueur"}),
        ])]);
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        let demandes = serveur.demandes.borrow();
        let demande = &demandes[0];
        assert_eq!(demande.outil_impose.as_deref(), Some(NOM_OUTIL));
        assert!(demande.delai == DELAI_PLAN && DELAI_PLAN == 25);
        assert_eq!(demande.budget, Some(BUDGET_PLAN));
        let schema = &demande.outils[0]["function"];
        let entree = &schema["parameters"]["properties"]["plan"]["items"]["properties"];
        assert_eq!(entree["pnj"]["enum"], json!(["tireur", "voyou"]));
        assert_eq!(entree["cible"]["enum"], json!(["joueur"]));
        assert_eq!(
            entree["intention"]["enum"],
            json!(["attaquer", "s'abriter", "viser", "fuir", "se rendre"])
        );
        let texte = demande.messages[1]["content"].as_str().unwrap();
        assert!(texte.contains("voyou (Voyou), caractère : colérique ; Couteau ; indemne"));
        assert!(texte.contains("tireur (Tireur), caractère : peureux ; Pistolet lourd (8 balles) ; indemne"));
        assert!(texte.contains("Décor : encombré") && texte.contains("joueur (Kaito, indemne)"));
        assert!(texte.contains("personne n'a été blessé"));
    }

    #[test]
    fn le_schema_et_la_demande_sont_ceux_de_la_0_3() {
        let (ids, c) = combat_planifie();
        let serveur = Serveur::new(vec![plan_de(&[])]);
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        let demandes = serveur.demandes.borrow();
        // relevé avec la 0.3 (json.dumps du schéma, et les messages)
        assert_eq!(
            serde_json::to_string(&demandes[0].outils[0]).unwrap(),
            r#"{"type":"function","function":{"name":"plan_du_round","description":"Le plan du round : une entrée par PNJ à jouer. Intentions : attaquer (une cible), viser (une cible, tireur), s'abriter (tireur, se met à couvert), fuir ou se rendre (seulement un PNJ éprouvé).","parameters":{"type":"object","properties":{"plan":{"type":"array","items":{"type":"object","properties":{"pnj":{"type":"string","enum":["tireur","voyou"]},"intention":{"type":"string","enum":["attaquer","s'abriter","viser","fuir","se rendre"]},"cible":{"type":"string","enum":["joueur"]}},"required":["pnj","intention"]}}},"required":["plan"]}}}"#
        );
        assert_eq!(
            demandes[0].messages[0],
            json!({"role": "system", "content": SYSTEME})
        );
        assert_eq!(
            demandes[0].messages[1]["content"],
            "Round 1. Décor : encombré.\nCibles possibles : joueur (Kaito, indemne).\nPNJ à jouer :\n- voyou \
             (Voyou), caractère : colérique ; Couteau ; indemne\n- tireur (Tireur), caractère : peureux ; Pistolet \
             lourd (8 balles) ; indemne\nAu round précédent : personne n'a été blessé."
        );
    }

    #[test]
    fn un_pnj_sans_caractere_le_dit() {
        let (ids, mut c) = combat_planifie();
        let serveur = plan_scripte(json!([]));
        c.combattants[VOYOU].caractere = String::new();
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        let recus = serveur.recus.borrow();
        let texte = recus[0].0[1]["content"].as_str().unwrap();
        assert!(texte.contains("caractère : aucun en particulier"));
    }

    #[test]
    fn un_pnj_eprouve_peut_fuir_et_le_plan_le_sait() {
        let (ids, mut c) = combat_planifie();
        let serveur = plan_scripte(json!([{"pnj": "voyou", "intention": "fuir"}]));
        c.combattants[VOYOU].fiche.set_pv(3);
        let mut p = planificateur(&serveur, &ids);
        let plan = appeler(&mut p, &c).unwrap();
        let recus = serveur.recus.borrow();
        let texte = recus[0].0[1]["content"].as_str().unwrap();
        assert!(texte.contains("éprouvé (la moitié de ses PV) : il peut fuir ou se rendre"));
        assert_eq!(
            plan,
            [(VOYOU, Choix::nouveau(Intention::Fuir, None))]
                .into_iter()
                .collect::<Plan>()
        );
    }

    #[test]
    fn une_entree_illisible_ou_illegale_est_ecartee_et_le_plan_devient_partiel() {
        for entree in [
            json!({"pnj": "inconnu", "intention": "attaquer", "cible": "joueur"}), // un PNJ qui n'existe pas
            json!({"pnj": "voyou", "intention": "danser"}),                        // hors de la liste fermée
            json!({"pnj": "voyou", "intention": "attaquer"}),                      // une attaque sans cible
            json!({"pnj": "voyou", "intention": "attaquer", "cible": "tireur"}), // une cible de son propre camp
            json!({"pnj": "voyou", "intention": "fuir"}),                        // fuir sans être éprouvé
            json!({"pnj": "voyou", "intention": "se rendre"}),
            json!("n'importe quoi"),
        ] {
            let (ids, c) = combat_planifie();
            let serveur = Serveur::new(vec![plan_de(&[
                entree,
                json!({"pnj": "tireur", "intention": "s'abriter"}),
            ])]);
            let mut p = planificateur(&serveur, &ids);
            let plan = appeler(&mut p, &c).unwrap();
            // le voyou retombe sur l'IA
            assert_eq!(
                plan,
                [(TIREUR, Choix::nouveau(Intention::SAbriter, None))]
                    .into_iter()
                    .collect::<Plan>()
            );
            assert!(p.stats.plans_valides == 0 && p.stats.plans_partiels == 1);
        }
    }

    #[test]
    fn un_pnj_en_double_garde_sa_premiere_entree() {
        let (ids, c) = combat_planifie();
        let serveur = plan_scripte(json!([
            {"pnj": "voyou", "intention": "attaquer", "cible": "joueur"},
            {"pnj": "voyou", "intention": "s'abriter"},
            {"pnj": "tireur", "intention": "s'abriter"},
        ]));
        let mut p = planificateur(&serveur, &ids);
        let plan = appeler(&mut p, &c).unwrap();
        assert_eq!(plan[&VOYOU], Choix::nouveau(Intention::Attaquer, Some(JOUEUR)));
        assert_eq!(p.stats.plans_partiels, 1);
    }

    #[test]
    fn un_pnj_qui_a_craque_ou_qui_est_tombe_n_est_pas_planifie() {
        let (ids, mut c) = combat_planifie();
        let serveur = plan_scripte(json!([{"pnj": "voyou", "intention": "attaquer", "cible": "joueur"}]));
        c.combattants[TIREUR].moral = Moral::EnFuite;
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        let recus = serveur.recus.borrow();
        let texte = recus[0].0[1]["content"].as_str().unwrap();
        assert!(!texte.split("PNJ à jouer :").nth(1).unwrap().contains("tireur ("));
    }

    #[test]
    fn rien_a_planifier_ne_demande_rien() {
        let (ids, mut c) = combat_planifie();
        let serveur = Serveur::default();
        for i in [VOYOU, TIREUR] {
            c.combattants[i].fiche.set_etat(Etat::Inconscient);
        }
        let mut p = planificateur(&serveur, &ids);
        assert_eq!(appeler(&mut p, &c), None);
        assert!(serveur.demandes.borrow().is_empty());
    }

    #[test]
    fn une_reponse_illisible_donne_la_main_a_l_ia() {
        for reponse in [
            // pas d'appel d'outil
            json!({"choices": [{"message": {"role": "assistant", "content": "Je pense qu'ils attaquent."}}]}),
            reponse_brute(NOM_OUTIL, json!("{pas du json")),
            plan_de(&[])
                .map(|r| {
                    let mut r = r;
                    r["choices"][0]["message"]["tool_calls"][0]["function"]["name"] = json!("autre_outil");
                    r
                })
                .unwrap(),
            reponse_brute(NOM_OUTIL, json!(r#"{"plan": "attaquer"}"#)),
            json!({"choices": []}),
        ] {
            let (ids, c) = combat_planifie();
            let serveur = Serveur::new(vec![Ok(reponse)]);
            let mut p = planificateur(&serveur, &ids);
            assert_eq!(appeler(&mut p, &c), None);
            assert!(p.stats.echecs == 1 && p.pannes == 1);
        }
    }

    #[test]
    fn un_serveur_muet_ou_trop_lent_donne_la_main_a_l_ia() {
        let (ids, c) = combat_planifie();
        let serveur = Serveur::new(vec![Err(ErreurLLM::PasDeReponse("délai dépassé".to_string()))]);
        let mut p = planificateur(&serveur, &ids);
        assert_eq!(appeler(&mut p, &c), None);
        assert!(p.stats.echecs == 1 && p.stats.durees.len() == 1);
        assert_eq!(p.derniere_erreur, "Le serveur n'a pas répondu : délai dépassé");
    }

    #[test]
    fn apres_deux_rounds_sans_plan_on_cesse_de_demander_pour_ce_combat() {
        let (ids, c) = combat_planifie();
        let serveur = Serveur::new((0..PANNES_MAX).map(|_| muet()).collect());
        let mut p = planificateur(&serveur, &ids);
        for _ in 0..PANNES_MAX + 2 {
            assert_eq!(appeler(&mut p, &c), None);
        }
        assert!(serveur.demandes.borrow().len() == PANNES_MAX as usize && PANNES_MAX == 2);
    }

    #[test]
    fn un_plan_utilisable_remet_les_pannes_a_zero() {
        let (ids, c) = combat_planifie();
        let serveur = Serveur::new(vec![
            muet(),
            plan_de(&[json!({"pnj": "voyou", "intention": "s'abriter"})]),
            muet(),
        ]);
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        appeler(&mut p, &c);
        assert_eq!(p.pannes, 0);
        appeler(&mut p, &c);
        assert_eq!(p.pannes, 1);
    }

    #[test]
    fn les_durees_et_la_mediane_se_gardent() {
        let (ids, c) = combat_planifie();
        let abri = || plan_de(&[json!({"pnj": "voyou", "intention": "s'abriter"})]);
        let serveur = Serveur::new(vec![abri(), abri()]);
        let mut p = planificateur(&serveur, &ids);
        appeler(&mut p, &c);
        appeler(&mut p, &c);
        assert!(p.stats.durees.len() == 2 && p.stats.mediane() >= 0.0);
        let s = Statistiques {
            durees: vec![3.0, 1.0, 2.0, 5.0],
            ..Statistiques::default()
        };
        assert_eq!(s.mediane(), 3.0); // la plus haute des deux du milieu, comme la 0.3
    }

    #[test]
    fn un_plan_complet_se_joue_dans_la_boucle_et_le_repli_se_joue_pour_les_autres() {
        let (ids, mut c) = combat_planifie();
        let serveur = plan_scripte(json!([{"pnj": "tireur", "intention": "s'abriter"}]));
        // le voyou (70) joue avant Kaito : il attaque et rate
        c.des = Des::truques(&[90, 50]);
        let p = Rc::new(RefCell::new(planificateur(&serveur, &ids)));
        let mut auto = CombatAuto::nouveau(c);
        auto.planificateur = Some(PlanificateurLLM::dans_la_boucle(Rc::clone(&p)));
        let rapports = auto.avancer(None);
        let voyou: Vec<Vec<Geste>> = rapports.iter().filter(|r| r.qui == VOYOU).map(gestes).collect();
        assert_eq!(voyou, [vec![Geste::Attaquer]]); // absent du plan : l'IA
        assert_eq!(auto.fin(), Fin::EnCours);
        assert_eq!(p.borrow().stats.appels, 1);
        assert_eq!(
            auto.combat.combattants[JOUEUR].budget.utilise(TypeAction::Simple),
            0
        );
    }

    // === Le client LLM ===================================================================================================

    #[test]
    fn la_requete_impose_l_outil_seulement_quand_on_le_demande() {
        let outils = [json!({"type": "function", "function": {"name": "plan_du_round"}})];
        let sans = Options {
            outils: Some(&outils),
            ..Options::default()
        };
        assert!(requete(&[], &sans).get("tool_choice").is_none());
        let impose = Options {
            outil_impose: Some("plan_du_round"),
            ..sans.clone()
        };
        assert_eq!(
            requete(&[], &impose)["tool_choice"],
            json!({"type": "function", "function": {"name": "plan_du_round"}})
        );
        // sans outils, rien à imposer
        let rien = Options {
            outils: None,
            ..impose
        };
        assert!(requete(&[], &rien).get("tool_choice").is_none());
    }
}
