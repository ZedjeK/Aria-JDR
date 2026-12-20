//! La table de jeu : le joueur parle, le MJ (le LLM) appelle le moteur, puis raconte.
//!
//! Un tour : la phrase du joueur part au LLM avec les outils du moteur. Tant que le LLM appelle des outils, la
//! session les exécute et lui renvoie les résultats ; quand il répond en texte, c'est sa narration, et le tour est
//! fini. C'est la même boucle que celle du banc d'essai : le MJ qui joue est exactement celui qui a été qualifié.
//!
//! La conversation garde tout l'historique tant qu'elle tient dans le contexte du modèle. Quand elle déborde, les
//! plus vieux échanges sont oubliés (une fenêtre glissante) ; le prompt système, lui, reste toujours, avec le bloc
//! Mémoire de la campagne (`memoire`), remis à jour avant chaque requête. Des échanges oubliés, le moteur garde le
//! fil : les phrases du joueur et les lignes de ses jets, qui rejoignent le prompt système.
//!
//! Porté de `aria/table.py` (0.3). Le prompt système du MJ (`aria/mj.py`) est donné à la table
//! ([`PromptSysteme`]) : elle lui passe ce qu'elle sait (la scène, la mémoire, le fil, les familles d'outils…).
//! Les messages envoyés au LLM sont ceux de la 0.3, au format OpenAI, et leur taille se mesure comme en Python
//! (le JSON de `json.dumps`, compté en caractères).

use std::time::Instant;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::combat_auto::ModeCombat;
use crate::compte_rendu::{Contexte, decrire};
use crate::llm::{DELAI_REPONSE, Discuter, ErreurLLM, MESSAGE_FIN_REFLEXION, Options, PLAFOND_JETONS};
use crate::memoire::BLOC_MAX;
use crate::optimiseur::CONTEXTE_CIBLE;
use crate::outils::Session;
use crate::personnage::Personnage;
use crate::univers::Univers;
use crate::{familles, meteo, noms, trame};

/// Allers-retours avec le modèle pour une seule action du joueur.
pub const TOURS_MAX: usize = 8;
/// Jetons laissés libres pour les appels d'outils et les résultats d'un tour.
pub const RESERVE_TOUR: i64 = 2500;
/// Caractères du fil des échanges oubliés, environ 600 jetons.
pub const FIL_MAX: usize = 2000;
/// Caractères gardés d'une phrase du joueur.
pub const PHRASE_MAX: usize = 120;
/// Réflexion d'un récit de combat : les faits sont donnés, il n'y a rien à décider.
pub const BUDGET_RECIT: u32 = 128;
pub const OUVERTURE: &str =
    "[Début de la partie] Présente la scène d'ouverture au joueur, puis rends-lui la main.";
pub const REPRISE: &str = "[Reprise de la partie] Rappelle au joueur en deux phrases où on en était, d'après ta \
                           mémoire, puis rends-lui la main.";

/// Un appel d'outil du MJ pendant un tour : l'outil, ses arguments (le texte brut si le LLM a envoyé un JSON
/// illisible), le résultat du moteur.
#[derive(Debug, Clone, PartialEq)]
pub struct AppelOutil {
    pub outil: String,
    pub arguments: Value,
    pub resultat: Value,
}

impl AppelOutil {
    /// Le moteur a accepté l'appel.
    pub fn reussi(&self) -> bool {
        self.resultat.get("erreur").is_none()
    }
}

/// Un tour du MJ : sa narration, et ses appels d'outils dans l'ordre, erreurs comprises.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tour {
    pub narration: String,
    pub appels: Vec<AppelOutil>,
    /// Le MJ tournait en rond : arrêté au bout de [`TOURS_MAX`].
    pub interrompu: bool,
    /// Jetons générés par le modèle pendant le tour.
    pub jetons: i64,
    /// En secondes, au dixième.
    pub duree: f64,
    /// La réflexion du MJ a été coupée par son budget avant une narration : celle-ci a été redemandée sans
    /// réflexion (#108).
    pub reflexion_coupee: bool,
}

/// Le bilan noté au journal quand des narrations ont été redemandées, la réflexion du MJ coupée par son budget.
pub fn bilan_des_coupures(nombre: u32) -> String {
    let fois = if nombre > 1 {
        format!(" ({nombre} fois)")
    } else {
        String::new()
    };
    format!("Réflexion du MJ coupée par son budget : narration redemandée sans réflexion{fois}.")
}

// --- Le prompt système -------------------------------------------------------------------------------------------

/// Ce que la table donne au prompt système du MJ (les arguments de `mj.prompt_systeme` de la 0.3).
pub struct ArgumentsDuPrompt<'s> {
    pub univers: &'s Univers,
    pub personnage: &'s Personnage,
    /// Ce que le MJ sait de la situation en cours (lieu, PNJ présents…).
    pub scene: &'s str,
    /// Le bloc Mémoire de la campagne (mémoire, trame, météo).
    pub memoire: &'s str,
    /// Ce que le moteur a gardé des échanges de la session sortis de la conversation.
    pub fil: &'s str,
    /// La campagne a un monde.
    pub monde: bool,
    /// L'aléatoire du monde (les noms) est actif.
    pub aleatoire: bool,
    /// Les lignes de pilotage d'un combat mené par le MJ ; faux quand le code mène les combats à pied.
    pub combat_classique: bool,
    /// Avec les familles d'outils : celles sous la main, et celles que le MJ peut ouvrir avec leur résumé.
    pub familles: Option<(Vec<String>, IndexMap<String, String>)>,
}

/// Le prompt système du MJ, d'après ce que la table lui donne.
pub type PromptSysteme<'p> = dyn Fn(&ArgumentsDuPrompt<'_>) -> String + 'p;

// --- Le JSON de Python -------------------------------------------------------------------------------------------

/// Le texte de `json.dumps(valeur)` de Python : « , » et « : » suivis d'une espace ; `ascii` : les caractères hors
/// ASCII échappés (`ensure_ascii=True`, le défaut de Python), sinon écrits tels quels.
pub fn json_python(valeur: &Value, ascii: bool) -> String {
    let mut texte = String::new();
    ecrire_json(valeur, ascii, &mut texte);
    texte
}

fn ecrire_json(valeur: &Value, ascii: bool, texte: &mut String) {
    match valeur {
        Value::Null => texte.push_str("null"),
        Value::Bool(b) => texte.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => texte.push_str(&n.to_string()),
        Value::String(s) => ecrire_texte(s, ascii, texte),
        Value::Array(liste) => {
            texte.push('[');
            for (i, v) in liste.iter().enumerate() {
                if i > 0 {
                    texte.push_str(", ");
                }
                ecrire_json(v, ascii, texte);
            }
            texte.push(']');
        }
        Value::Object(objet) => {
            texte.push('{');
            for (i, (cle, v)) in objet.iter().enumerate() {
                if i > 0 {
                    texte.push_str(", ");
                }
                ecrire_texte(cle, ascii, texte);
                texte.push_str(": ");
                ecrire_json(v, ascii, texte);
            }
            texte.push('}');
        }
    }
}

fn ecrire_texte(s: &str, ascii: bool, texte: &mut String) {
    texte.push('"');
    for c in s.chars() {
        match c {
            '"' => texte.push_str("\\\""),
            '\\' => texte.push_str("\\\\"),
            '\n' => texte.push_str("\\n"),
            '\r' => texte.push_str("\\r"),
            '\t' => texte.push_str("\\t"),
            '\u{8}' => texte.push_str("\\b"),
            '\u{c}' => texte.push_str("\\f"),
            c if u32::from(c) < 0x20 || (ascii && u32::from(c) > 0x7e) => {
                let mut unites = [0u16; 2];
                for unite in c.encode_utf16(&mut unites) {
                    texte.push_str(&format!("\\u{unite:04x}"));
                }
            }
            c => texte.push(c),
        }
    }
    texte.push('"');
}

/// La longueur d'un texte comme la compte Python (en caractères).
fn longueur(texte: &str) -> usize {
    texte.chars().count()
}

fn caracteres(messages: &[Value]) -> usize {
    messages.iter().map(|m| longueur(&json_python(m, false))).sum()
}

fn en_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Le fil des échanges oubliés : les phrases du joueur et les lignes du moteur (jets, dégâts…), qui sont des
/// faits. La narration du MJ, elle, part : la mémoire en garde l'essentiel.
fn fil_des_oublies(oublies: &[Value], session: &dyn Contexte) -> Vec<String> {
    let mut lignes = Vec::new();
    let mut appels: Map<String, Value> = Map::new();
    for message in oublies {
        let role = message.get("role").and_then(Value::as_str).unwrap_or_default();
        if role == "user"
            && let Some(phrase) = message.get("content").and_then(Value::as_str)
            && !phrase.starts_with('[')
        {
            let phrase = if longueur(phrase) > PHRASE_MAX {
                let debut: String = phrase.chars().take(PHRASE_MAX - 1).collect();
                format!("{debut}…")
            } else {
                phrase.to_string()
            };
            lignes.push(format!("- Le joueur : « {phrase} »"));
        }
        if let Some(liste) = message.get("tool_calls").and_then(Value::as_array) {
            for appel in liste {
                let id = appel.get("id").and_then(Value::as_str).unwrap_or_default();
                if let Some(fonction) = appel.get("function") {
                    appels.insert(id.to_string(), fonction.clone());
                }
            }
        }
        if role != "tool" {
            continue;
        }
        let id = message
            .get("tool_call_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(fonction) = appels
            .get(id)
            .filter(|f| f.as_object().is_some_and(|o| !o.is_empty()))
        else {
            continue;
        };
        // Un appel illisible ne laisse pas de trace.
        let (Some(nom), Some(arguments)) = (
            fonction.get("name").and_then(Value::as_str),
            fonction.get("arguments"),
        ) else {
            continue;
        };
        let arguments = match arguments {
            Value::String(texte) => match serde_json::from_str::<Value>(texte) {
                Ok(v) => v,
                Err(_) => continue,
            },
            autre => autre.clone(),
        };
        let Some(Ok(resultat)) = message
            .get("content")
            .and_then(Value::as_str)
            .map(serde_json::from_str::<Value>)
        else {
            continue;
        };
        lignes.extend(
            decrire(nom, &arguments, &resultat, session)
                .iter()
                .map(|ligne| format!("  - {}", ligne.trim())),
        );
    }
    lignes
}

// --- La table ----------------------------------------------------------------------------------------------------

/// Ce qu'une table reçoit à sa création, en plus du serveur, de la session, du budget et du prompt.
#[derive(Debug, Clone)]
pub struct OptionsTable {
    pub scene: String,
    /// Ce qui s'est passé juste avant (appels d'outils compris), au format OpenAI.
    pub historique: Vec<Value>,
    /// La taille du contexte du modèle, en jetons.
    pub contexte: i64,
}

impl Default for OptionsTable {
    fn default() -> Self {
        Self {
            scene: String::new(),
            historique: Vec::new(),
            contexte: CONTEXTE_CIBLE,
        }
    }
}

/// La table de jeu : la session, le serveur du MJ, et la conversation.
pub struct Table<'a> {
    pub serveur: &'a dyn Discuter,
    pub session: Session,
    /// Le budget de réflexion du MJ.
    pub budget: Option<u32>,
    pub scene: String,
    /// Ce que le moteur garde des échanges oubliés.
    pub fil: Vec<String>,
    /// Le début du fil a lui-même été oublié.
    fil_coupe: bool,
    pub messages: Vec<Value>,
    /// La taille du prompt à ne pas dépasser, pour que la réponse tienne encore dans le contexte.
    pub limite: i64,
    /// (jetons du dernier prompt envoyé, nombre de messages à ce moment-là).
    mesure: (i64, usize),
    prompt: &'a PromptSysteme<'a>,
    /// Les narrations redemandées depuis le dernier relevé, la réflexion coupée par son budget (#108) : la partie
    /// les note au journal.
    pub reflexions_coupees: u32,
}

impl<'a> Table<'a> {
    /// Une table : le prompt système d'abord, puis l'historique.
    pub fn nouvelle(
        serveur: &'a dyn Discuter,
        session: Session,
        budget: Option<u32>,
        prompt: &'a PromptSysteme<'a>,
        options: OptionsTable,
    ) -> Self {
        let mut table = Self {
            serveur,
            session,
            budget,
            scene: options.scene,
            fil: Vec::new(),
            fil_coupe: false,
            messages: Vec::new(),
            limite: options.contexte - i64::from(PLAFOND_JETONS) - RESERVE_TOUR,
            mesure: (0, 0),
            prompt,
            reflexions_coupees: 0,
        };
        let systeme = table.systeme();
        table.messages.push(json!({"role": "system", "content": systeme}));
        table.messages.extend(options.historique);
        table
    }

    /// Le MJ présente la scène d'ouverture, ou rappelle où on en était quand la campagne reprend.
    pub fn ouvrir(&mut self, reprise: bool) -> Result<Tour, ErreurLLM> {
        self.tour(if reprise { REPRISE } else { OUVERTURE })
    }

    /// Joue une action du joueur. Rend une erreur si le serveur ne répond pas.
    pub fn tour(&mut self, joueur: &str) -> Result<Tour, ErreurLLM> {
        self.elaguer();
        self.messages.push(json!({"role": "user", "content": joueur}));
        let mut tour = Tour::default();
        let debut = Instant::now();
        let mut fini = false;
        for _ in 0..TOURS_MAX {
            let message = self.demander_au_propre(&mut tour, true, None)?;
            let appels: Vec<Value> = message
                .get("tool_calls")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if appels.is_empty() {
                tour.narration = contenu(&message);
                fini = true;
                break;
            }
            for appel in &appels {
                let fait = self.executer(appel);
                tour.appels.push(fait);
            }
        }
        if !fini {
            // Il tourne en rond : une dernière demande, sans outils, pour qu'il raconte ce qui s'est passé
            tour.interrompu = true;
            let message = self.demander_au_propre(&mut tour, false, None)?;
            tour.narration = contenu(&message);
        }
        tour.duree = (debut.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        Ok(tour)
    }

    /// Le MJ raconte ce que le code vient de jouer : sans outils, avec une courte réflexion (REGLES.md 7.8). Une fois
    /// le récit écrit, le message de faits est remplacé par `resume` dans la conversation. Rend une chaîne vide si
    /// le serveur ne répond pas : le combat continue avec les seules lignes du moteur.
    pub fn raconter_le_combat(&mut self, message: &str, resume: &str) -> String {
        self.elaguer();
        self.messages.push(json!({"role": "user", "content": message}));
        let position = self.messages.len() - 1;
        let narration = match self.demander_au_propre(&mut Tour::default(), false, Some(BUDGET_RECIT)) {
            Ok(reponse) => contenu(&reponse).trim().to_string(),
            Err(_) => String::new(),
        };
        if narration.is_empty() {
            self.messages.truncate(position); // rien à garder : ni les faits, ni un récit vide
            return String::new();
        }
        if let Some(m) = self.messages.get_mut(position) {
            m["content"] = Value::from(resume);
        }
        narration
    }

    /// Le prompt système, tel que le MJ le reçoit maintenant.
    pub fn systeme(&self) -> String {
        let s = &self.session;
        let mut lignes: Vec<String> = if self.fil_coupe {
            vec!["- (…)".to_string()]
        } else {
            Vec::new()
        };
        lignes.extend(self.fil.iter().cloned());
        let fil = lignes.join("\n");
        let nom_affiche = |nom: &str| s.univers.nom_affiche(nom).to_string();
        let la_trame = s.monde.as_ref().and_then(trame::trame_de);
        let blocs = [
            s.memoire.bloc(BLOC_MAX),
            trame::bloc(la_trame.as_ref()),
            meteo::bloc(s.monde.as_ref(), &nom_affiche),
        ];
        let memoire = blocs
            .into_iter()
            .filter(|b| !b.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        // Quand le code mène les combats à pied, le MJ n'a les lignes de pilotage que si le combat en cours est
        // classique
        let classique = !s.combat_par_le_code || s.mode_combat == Some(ModeCombat::Classique);
        let les_familles = s.familles.then(|| {
            let fermees = s
                .familles_fermees()
                .into_iter()
                .map(|f| {
                    let resume = familles::resume(&f).unwrap_or_default().to_string();
                    (f, resume)
                })
                .collect();
            (s.familles_ouvertes(), fermees)
        });
        let personnage = s.personnage.borrow();
        (self.prompt)(&ArgumentsDuPrompt {
            univers: &s.univers,
            personnage: &personnage,
            scene: &self.scene,
            memoire: &memoire,
            fil: &fil,
            monde: s.monde.is_some(),
            aleatoire: noms::actifs(s.monde.as_ref()),
            combat_classique: classique,
            familles: les_familles,
        })
    }

    /// Le MJ a pu écrire dans la mémoire pendant le tour : il voit toujours sa dernière version.
    fn rafraichir_systeme(&mut self) {
        let nouveau = self.systeme();
        let Some(premier) = self.messages.first_mut() else {
            return;
        };
        let ancien = premier
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if nouveau != ancien {
            let ecart = en_i64(longueur(&nouveau)) - en_i64(longueur(&ancien));
            premier["content"] = Value::from(nouveau);
            let (jetons, nombre) = self.mesure;
            if nombre != 0 {
                self.mesure = (jetons + ecart.div_euclid(3), nombre);
            }
        }
    }

    fn demander(
        &mut self,
        tour: &mut Tour,
        avec_outils: bool,
        budget: Option<u32>,
    ) -> Result<Value, ErreurLLM> {
        self.rafraichir_systeme();
        let schemas = if avec_outils {
            Some(self.session.schemas())
        } else {
            None
        };
        let options = Options {
            outils: schemas.as_deref(),
            budget: budget.or(self.budget),
            ..Options::default()
        };
        let reponse = self.serveur.discuter(&self.messages, &options, DELAI_REPONSE)?;
        let message = reponse
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .filter(|m| m.is_object())
            .cloned()
            .ok_or_else(|| ErreurLLM::PasDeReponse("réponse sans message".to_string()))?;
        let usage = reponse.get("usage");
        let entier = |cle: &str| {
            usage
                .and_then(|u| u.get(cle))
                .and_then(Value::as_i64)
                .unwrap_or(0)
        };
        tour.jetons += entier("completion_tokens");
        let prompt_tokens = entier("prompt_tokens");
        if prompt_tokens != 0 {
            self.mesure = (prompt_tokens, self.messages.len());
        }
        // La réflexion du modèle n'est pas renvoyée : elle prendrait de la place pour rien
        let garde: Map<String, Value> = message
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(cle, _)| matches!(cle.as_str(), "role" | "content" | "tool_calls"))
                    .map(|(cle, v)| (cle.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        self.messages.push(Value::Object(garde));
        Ok(message)
    }

    /// [`Self::demander`] ; mais si la réflexion du modèle a été coupée par son budget juste avant une narration,
    /// cette narration est oubliée et redemandée une fois, réflexion coupée : le modèle interrompu continue souvent sa
    /// réflexion dans le texte du joueur (#108). Ses appels d'outils, eux, sont gardés.
    fn demander_au_propre(
        &mut self,
        tour: &mut Tour,
        avec_outils: bool,
        budget: Option<u32>,
    ) -> Result<Value, ErreurLLM> {
        let message = self.demander(tour, avec_outils, budget)?;
        let appels = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if appels || budget.or(self.budget) == Some(0) || !reflexion_coupee(&message) {
            return Ok(message);
        }
        self.messages.pop(); // la narration suspecte ne reste pas dans la conversation
        tour.reflexion_coupee = true;
        self.reflexions_coupees += 1;
        self.demander(tour, avec_outils, Some(0))
    }

    fn executer(&mut self, appel: &Value) -> AppelOutil {
        let fonction = appel.get("function");
        let nom = fonction
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let brut = fonction
            .and_then(|f| f.get("arguments"))
            .cloned()
            .unwrap_or(Value::Null);
        let resultat = self.session.appeler(&nom, brut);
        let id = appel.get("id").cloned().unwrap_or_else(|| Value::from(""));
        self.messages.push(json!({"role": "tool", "tool_call_id": id,
                                  "content": json_python(&resultat, false)}));
        let arguments = self
            .session
            .journal
            .last()
            .map(|e| e.arguments.clone())
            .unwrap_or(Value::Null);
        AppelOutil {
            outil: nom,
            arguments,
            resultat,
        }
    }

    /// Les jetons du prompt : la dernière mesure du serveur, plus ce qui s'est ajouté depuis.
    pub fn taille_estimee(&self) -> i64 {
        let (jetons, nombre) = self.mesure;
        let depuis = self.messages.get(nombre..).unwrap_or_default();
        jetons + en_i64(caracteres(depuis) / 3) // ~3 caractères par jeton : on surestime
    }

    /// Oublie les plus vieux échanges tant que le prompt dépasse la limite. Garde le dernier échange.
    fn elaguer(&mut self) {
        let mut taille = self.taille_estimee();
        while taille > self.limite {
            let debuts: Vec<usize> = self
                .messages
                .iter()
                .enumerate()
                .filter(|(_, m)| m.get("role").and_then(Value::as_str) == Some("user"))
                .map(|(i, _)| i)
                .collect();
            let Some(&second) = debuts.get(1) else {
                return;
            };
            // Un échange va d'un message du joueur au suivant : outils et réponses partent avec lui
            let oublies: Vec<Value> = self.messages.drain(1..second).collect();
            let (jetons, nombre) = self.mesure;
            // ~4 caractères par jeton : on sous-estime ce qu'on enlève
            let restants = (en_i64(nombre) - en_i64(oublies.len())).max(1);
            self.mesure = (
                jetons - en_i64(caracteres(&oublies) / 4),
                usize::try_from(restants).unwrap_or(1),
            );
            self.garder_le_fil(&oublies);
            self.rafraichir_systeme();
            taille = self.taille_estimee();
        }
    }

    /// Garde des échanges oubliés la phrase du joueur et les lignes du moteur, dans une taille bornée.
    pub fn garder_le_fil(&mut self, oublies: &[Value]) {
        let lignes = fil_des_oublies(oublies, &self.session);
        self.fil.extend(lignes);
        while self.fil.iter().map(|l| longueur(l) + 1).sum::<usize>() > FIL_MAX {
            self.fil.remove(0);
            self.fil_coupe = true;
        }
    }
}

/// Vrai si la réflexion du message a été coupée par son budget : le serveur glisse alors [`MESSAGE_FIN_REFLEXION`]
/// avant de la fermer, et ce message reste dans `reasoning_content`.
fn reflexion_coupee(message: &Value) -> bool {
    message
        .get("reasoning_content")
        .and_then(Value::as_str)
        .is_some_and(|r| r.contains(MESSAGE_FIN_REFLEXION))
}

/// Le texte d'un message du LLM (`message.get("content") or ""`).
fn contenu(message: &Value) -> String {
    message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    //! `test_table.py`, avec le `ServeurScripte` du moteur ; et les relevés de la 0.3 (`tests/donnees/table`) :
    //! les mêmes scripts, rejoués, doivent envoyer au LLM exactement les mêmes messages.

    use super::*;
    use crate::banc::nouvelle_session;
    use crate::llm::{Replique, ServeurScripte};

    /// Le prompt de test, celui des relevés : il écrit ce que la table lui donne (le vrai prompt du MJ est
    /// `jeu::prompt_du_mj`).
    pub(crate) fn prompt_de_test(a: &ArgumentsDuPrompt<'_>) -> String {
        let section = |titre: &str, texte: &str| {
            if texte.is_empty() {
                String::new()
            } else {
                format!("\n## {titre}\n\n{texte}\n")
            }
        };
        let oui = |b: bool| if b { "True" } else { "False" };
        let familles = match &a.familles {
            Some((ouvertes, fermees)) => json!([ouvertes, fermees]),
            None => Value::Null,
        };
        format!(
            "MJ de {} pour {}.\n{}{}{}\nmonde={} aleatoire={} combat_classique={} familles={}",
            a.univers.nom,
            a.personnage.nom,
            section("Ce dont tu te souviens", a.memoire),
            section("La scène", a.scene),
            section("Plus tôt dans cette session", a.fil),
            oui(a.monde),
            oui(a.aleatoire),
            oui(a.combat_classique),
            json_python(&familles, false)
        )
    }

    pub(crate) fn appel(nom: &str, arguments: Value) -> (String, Value) {
        (nom.to_string(), arguments)
    }

    pub(crate) fn texte(t: &str) -> Replique {
        Replique::Texte(t.to_string())
    }

    pub(crate) fn appels(liste: Vec<(String, Value)>) -> Replique {
        Replique::Appels(liste)
    }

    fn nouvelle_table<'a>(serveur: &'a ServeurScripte, options: OptionsTable) -> Table<'a> {
        Table::nouvelle(
            serveur,
            nouvelle_session(1, "cyberpunk").unwrap(),
            Some(128),
            &prompt_de_test,
            options,
        )
    }

    fn table_simple(serveur: &ServeurScripte) -> Table<'_> {
        nouvelle_table(serveur, OptionsTable::default())
    }

    fn recu(serveur: &ServeurScripte, i: usize) -> (Vec<Value>, Option<Vec<Value>>) {
        serveur.recus.borrow()[i].clone()
    }

    #[test]
    fn le_json_s_ecrit_comme_json_dumps() {
        let v = json!({"a": [1, 2.5, null, true], "é": "l'été \"chaud\"\n\u{1}", "x": {}});
        assert_eq!(
            json_python(&v, false),
            r#"{"a": [1, 2.5, null, true], "é": "l'été \"chaud\"\n\u0001", "x": {}}"#
        );
        let echappe = ["\\u00e9", "\\ud83c\\udfb2", "\\u007f"]
            .map(|e| format!("\"{e}\""))
            .join(", ");
        assert_eq!(
            json_python(&json!(["é", "🎲", "\u{7f}"]), true),
            format!("[{echappe}]")
        );
    }

    #[test]
    fn un_tour_avec_un_jet() {
        let serveur = ServeurScripte::new(vec![
            appels(vec![appel(
                "test_competence",
                json!({"competence": "Piratage", "difficulte": "normale"}),
            )]),
            texte("La serrure cède."),
        ]);
        let tour = table_simple(&serveur).tour("Je pirate la porte.").unwrap();
        assert_eq!(tour.narration, "La serrure cède.");
        assert_eq!(tour.appels.len(), 1);
        assert!(tour.appels[0].outil == "test_competence" && tour.appels[0].reussi());
        assert!(tour.jetons == 10 && !tour.interrompu);
        let (messages, outils) = recu(&serveur, 1);
        let dernier = messages.last().unwrap();
        assert!(outils.is_some_and(|o| !o.is_empty()));
        assert!(dernier["role"] == "tool" && dernier["content"].as_str().unwrap().contains("\"jet\""));
    }

    #[test]
    fn la_reflexion_n_est_pas_gardee() {
        let serveur = ServeurScripte::new(vec![texte("Bonsoir.")]);
        let mut t = table_simple(&serveur);
        t.tour("Salut.").unwrap();
        assert_eq!(
            t.messages.last().unwrap(),
            &json!({"role": "assistant", "content": "Bonsoir."})
        );
    }

    #[test]
    fn une_narration_apres_une_reflexion_coupee_est_redemandee_sans_reflexion() {
        let serveur = ServeurScripte::new(vec![
            Replique::ApresCoupure("Je cherche l'atelier dans ma mémoire : il n'y est pas.".into()),
            texte("La ruelle est vide."),
        ]);
        let mut t = table_simple(&serveur);
        let tour = t.tour("J'entre dans l'atelier.").unwrap();
        // Le joueur ne lit que la seconde réponse, demandée réflexion coupée
        assert_eq!(tour.narration, "La ruelle est vide.");
        assert!(tour.reflexion_coupee);
        assert_eq!(*serveur.budgets.borrow(), vec![Some(128), Some(0)]);
        // La narration suspecte n'est pas restée dans la conversation
        let messages = &recu(&serveur, 1).0;
        assert_eq!(messages.last().unwrap()["content"], "J'entre dans l'atelier.");
        assert_eq!(
            t.messages.last().unwrap(),
            &json!({"role": "assistant", "content": "La ruelle est vide."})
        );
    }

    #[test]
    fn une_reflexion_qui_conclut_seule_ne_coute_rien_de_plus() {
        let serveur = ServeurScripte::new(vec![texte("Bonsoir.")]);
        let mut t = table_simple(&serveur);
        let tour = t.tour("Salut.").unwrap();
        assert!(!tour.reflexion_coupee && serveur.recus.borrow().len() == 1);
    }

    #[test]
    fn le_recit_du_combat_apres_une_reflexion_coupee_est_redemande() {
        let serveur = ServeurScripte::new(vec![
            Replique::ApresCoupure("Je dois raconter trois faits.".into()),
            texte("Le ganger recule sous ta rafale."),
        ]);
        let mut t = table_simple(&serveur);
        let recit = t.raconter_le_combat("[Combat : récit] faits", "[résumé]");
        assert_eq!(recit, "Le ganger recule sous ta rafale.");
        assert_eq!(*serveur.budgets.borrow(), vec![Some(BUDGET_RECIT), Some(0)]);
    }

    #[test]
    fn une_erreur_revient_au_mj() {
        let serveur = ServeurScripte::new(vec![
            appels(vec![appel(
                "test_competence",
                json!({"competence": "Pirater", "difficulte": "normale"}),
            )]),
            texte("Oups."),
        ]);
        let tour = table_simple(&serveur).tour("Je pirate la porte.").unwrap();
        assert!(!tour.appels[0].reussi());
        let (messages, _) = recu(&serveur, 1);
        assert!(
            messages.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .contains("erreur")
        );
    }

    #[test]
    fn l_historique_reste_d_un_tour_a_l_autre() {
        let serveur = ServeurScripte::new(vec![texte("Une ruelle sous la pluie."), texte("Tu avances.")]);
        let mut t = nouvelle_table(
            &serveur,
            OptionsTable {
                scene: "Une ruelle.".into(),
                ..OptionsTable::default()
            },
        );
        t.ouvrir(false).unwrap();
        t.tour("J'avance.").unwrap();
        let (messages, _) = recu(&serveur, 1);
        assert!(
            messages[0]["role"] == "system"
                && messages[0]["content"].as_str().unwrap().contains("Une ruelle.")
        );
        let roles: Vec<&str> = messages[1..]
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(messages[1]["content"], OUVERTURE);
    }

    #[test]
    fn le_mj_qui_tourne_en_rond_doit_raconter() {
        let mut script = vec![appels(vec![appel("etat", json!({}))]); TOURS_MAX];
        script.push(texte("Bon, je raconte."));
        let serveur = ServeurScripte::new(script);
        let tour = table_simple(&serveur).tour("Je regarde autour.").unwrap();
        assert!(tour.interrompu && tour.narration == "Bon, je raconte.");
        assert_eq!(tour.appels.len(), TOURS_MAX);
        assert!(serveur.recus.borrow().last().unwrap().1.is_none()); // la dernière demande est faite sans outils
    }

    #[test]
    fn les_vieux_echanges_sont_oublies() {
        let mut script = Vec::new();
        for _ in 0..6 {
            script.push(appels(vec![appel("etat", json!({}))]));
            script.push(texte("Réponse."));
        }
        let serveur = ServeurScripte::new(script);
        let mut t = table_simple(&serveur);
        for i in 0..6 {
            t.tour(&format!("Action {i}")).unwrap();
        }
        assert_eq!(t.messages.len(), 1 + 6 * 4); // rien n'est oublié tant que ça tient
        serveur.prompt_tokens.set(u64::try_from(t.limite + 500).unwrap()); // le serveur annonce un prompt trop gros
        serveur.rejouer(vec![texte("Encore.")]);
        t.tour("Action 6").unwrap();
        t.tour("Action 7").unwrap();
        let roles: Vec<&str> = t.messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert!(roles[0] == "system" && roles[1] == "user"); // jamais un résultat d'outil orphelin
        assert_ne!(t.messages[1]["content"], "Action 0");
        assert_eq!(t.messages[t.messages.len() - 2]["content"], "Action 7");
    }

    #[test]
    fn le_dernier_echange_n_est_jamais_oublie() {
        // « Tu esquives ou tu ripostes ? » doit rester visible quand le joueur répond « J'esquive »
        let serveur = ServeurScripte::new(vec![texte("Un."), texte("Deux."), texte("Trois.")]);
        serveur.prompt_tokens.set(10u64.pow(6));
        let mut t = table_simple(&serveur);
        for phrase in ["Premier", "Second", "Troisième"] {
            t.tour(phrase).unwrap();
        }
        let contenus: Vec<&str> = t.messages[1..]
            .iter()
            .map(|m| m["content"].as_str().unwrap())
            .collect();
        assert_eq!(contenus, ["Second", "Deux.", "Troisième", "Trois."]);
    }

    #[test]
    fn le_mj_voit_sa_memoire_tout_de_suite() {
        let serveur = ServeurScripte::new(vec![
            appels(vec![appel(
                "ouvrir_fil",
                json!({"identifiant": "dette_mori", "fil": "Mori doit un service à Kaito."}),
            )]),
            texte("Mori hoche la tête."),
        ]);
        let mut t = table_simple(&serveur);
        assert!(
            !t.messages[0]["content"]
                .as_str()
                .unwrap()
                .contains("## Ce dont tu te souviens")
        );
        t.tour("Je rappelle à Mori qu'il me doit un service.").unwrap();
        let avant = recu(&serveur, 0).0[0]["content"].as_str().unwrap().to_string();
        let apres = recu(&serveur, 1).0[0]["content"].as_str().unwrap().to_string();
        assert!(!avant.contains("dette_mori"));
        assert!(apres.contains(
            "## Ce dont tu te souviens\n\n### Fils ouverts\n- dette_mori : Mori doit un service à Kaito."
        ));
    }

    #[test]
    fn le_fil_des_echanges_oublies_reste() {
        let serveur = ServeurScripte::new(vec![
            appels(vec![appel(
                "test_competence",
                json!({"competence": "Piratage", "difficulte": "normale"}),
            )]),
            texte("La porte s'ouvre."),
            texte("Tu entres."),
        ]);
        let mut t = table_simple(&serveur);
        t.tour("Je pirate la porte.").unwrap();
        t.tour("J'entre.").unwrap();
        serveur.prompt_tokens.set(u64::try_from(t.limite + 500).unwrap());
        t.tour("Je regarde autour de moi.").unwrap(); // le serveur annonce un prompt trop gros…
        t.tour("Je fouille le bureau.").unwrap(); // … donc le tour suivant oublie les plus vieux échanges
        let systeme = t.messages[0]["content"].as_str().unwrap().to_string();
        assert!(systeme.contains("## Plus tôt dans cette session"));
        assert!(systeme.contains("- Le joueur : « Je pirate la porte. »"));
        assert!(systeme.contains("  - 🎲 Piratage : ")); // le jet, tel que le joueur l'a vu
        assert!(!systeme.contains("La porte s'ouvre.")); // la narration, elle, est oubliée
    }

    #[test]
    fn le_fil_est_borne() {
        let serveur = ServeurScripte::new(Vec::new());
        let mut t = table_simple(&serveur);
        let oublies: Vec<Value> = (0..30)
            .map(|i| json!({"role": "user", "content": format!("Action {i} {}", "x".repeat(200))}))
            .collect();
        t.garder_le_fil(&oublies);
        assert!(t.fil.iter().map(|l| longueur(l) + 1).sum::<usize>() <= FIL_MAX);
        let dernier = t.fil.last().unwrap();
        assert!(dernier.starts_with("- Le joueur : « Action 29") && dernier.ends_with("… »"));
        assert_eq!(t.systeme().matches("- (…)").count(), 1);
    }

    // --- Les relevés de la 0.3 ---------------------------------------------------------------------------------

    fn replique(v: &Value) -> Replique {
        match v {
            Value::String(t) => Replique::Texte(t.clone()),
            Value::Array(liste) => Replique::Appels(
                liste
                    .iter()
                    .map(|a| (a[0].as_str().unwrap().to_string(), a[1].clone()))
                    .collect(),
            ),
            autre => panic!("réplique illisible : {autre}"),
        }
    }

    fn tour_en_json(tour: &Tour) -> Value {
        let appels: Vec<Value> = tour
            .appels
            .iter()
            .map(|a| json!({"outil": a.outil, "arguments": a.arguments, "resultat": a.resultat}))
            .collect();
        json!({"narration": tour.narration, "interrompu": tour.interrompu, "jetons": tour.jetons,
               "appels": appels})
    }

    /// Rejoue un relevé de `releve_table.py` : mêmes requêtes au LLM (messages, outils, budget), mêmes tours, même
    /// conversation et même fil à la fin. `session` : la session déjà préparée (les situations du banc).
    pub(crate) fn rejouer(releve: &str, session: Session) {
        let r: Value = serde_json::from_str(releve).unwrap();
        let nom = r["nom"].as_str().unwrap();
        let serveur = ServeurScripte::new(r["script"].as_array().unwrap().iter().map(replique).collect());
        let options = OptionsTable {
            scene: r["scene"].as_str().unwrap().to_string(),
            historique: r["historique"].as_array().unwrap().clone(),
            contexte: r["contexte"].as_i64().unwrap_or(CONTEXTE_CIBLE),
        };
        let mut t = Table::nouvelle(&serveur, session, Some(128), &prompt_de_test, options);
        let mut resultats = Vec::new();
        for action in r["actions"].as_array().unwrap() {
            match action[0].as_str().unwrap() {
                "ouvrir" => resultats.push(tour_en_json(&t.ouvrir(action[1].as_bool().unwrap()).unwrap())),
                "tour" => resultats.push(tour_en_json(&t.tour(action[1].as_str().unwrap()).unwrap())),
                "recit" => resultats.push(json!({"recit": t.raconter_le_combat(
                    action[1].as_str().unwrap(),
                    action[2].as_str().unwrap()
                )})),
                "prompt_tokens" => {
                    let n = match &action[1] {
                        Value::String(_) => t.limite + 500,
                        v => v.as_i64().unwrap(),
                    };
                    serveur.prompt_tokens.set(u64::try_from(n).unwrap());
                }
                autre => panic!("action inconnue : {autre}"),
            }
        }
        let attendues = r["requetes"].as_array().unwrap();
        let recus = serveur.recus.borrow();
        assert_eq!(recus.len(), attendues.len(), "{nom} : nombre de requêtes");
        for (k, ((messages, outils), attendue)) in recus.iter().zip(attendues).enumerate() {
            for (i, (m, a)) in messages
                .iter()
                .zip(attendue["messages"].as_array().unwrap())
                .enumerate()
            {
                assert_eq!(
                    json_python(m, false),
                    json_python(a, false),
                    "{nom}, requête {k}, message {i}"
                );
            }
            assert_eq!(
                messages.len(),
                attendue["messages"].as_array().unwrap().len(),
                "{nom}, requête {k}"
            );
            let noms: Option<Vec<Value>> = outils
                .as_ref()
                .map(|o| o.iter().map(|x| x["function"]["name"].clone()).collect());
            assert_eq!(
                noms.map(Value::Array).unwrap_or(Value::Null),
                attendue["outils"],
                "{nom}, requête {k}"
            );
            assert_eq!(
                json!(serveur.budgets.borrow()[k]),
                attendue["budget"],
                "{nom}, requête {k} : le budget"
            );
        }
        assert_eq!(
            json_python(&Value::Array(resultats), false),
            json_python(&r["resultats"], false),
            "{nom}"
        );
        assert_eq!(
            json_python(&Value::Array(t.messages.clone()), false),
            json_python(&r["messages"], false)
        );
        assert_eq!(json!(t.fil), r["fil"], "{nom} : le fil");
    }

    #[test]
    fn les_tours_de_la_0_3_envoient_les_memes_messages() {
        for releve in [
            include_str!("../tests/donnees/table/un-tour-avec-un-jet.json"),
            include_str!("../tests/donnees/table/ouverture-memoire-et-erreur.json"),
            include_str!("../tests/donnees/table/reprise.json"),
            include_str!("../tests/donnees/table/tourne-en-rond.json"),
            include_str!("../tests/donnees/table/fenetre-glissante.json"),
            include_str!("../tests/donnees/table/petit-contexte.json"),
        ] {
            rejouer(releve, nouvelle_session(1, "cyberpunk").unwrap());
        }
    }
}
