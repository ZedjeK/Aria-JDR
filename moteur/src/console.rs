//! Comment le moteur parle au joueur : poser une question (`entree`), écrire (`sortie`), proposer un choix dans une
//! liste fermée (`choisir`), et publier ce que la page dessine (la carte de la campagne, celle du combat).
//!
//! En console, ce sont l'entrée et la sortie standard ; dans l'appli, la partie en cours, qui tourne dans un fil de
//! travail et que la page lit. Quand le joueur arrête la partie, la console rend `Interrompu` : le moteur ferme alors
//! proprement ce qu'il a ouvert (comme `EOFError` dans la 0.3).

use serde_json::Value;

use crate::choix::OptionChoix;

/// Le joueur a arrêté la partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Partie interrompue.")]
pub struct Interrompu;

/// Ce que le moteur attend de l'endroit où l'on joue.
pub trait Console {
    /// Pose une question et attend la réponse du joueur.
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu>;

    /// Écrit une ligne pour le joueur.
    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu>;

    /// Propose un choix dans une liste fermée et rend l'indice de l'option choisie (jamais une option grisée).
    fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu>;

    /// Vrai si cette console sait proposer un choix ; sinon le moteur garde le comportement d'avant les menus
    /// (c'est le MJ qui mène le combat, REGLES.md 7.8).
    fn sait_choisir(&self) -> bool {
        true
    }

    /// La carte de la campagne, posée avant chaque saisie du joueur ; `None` : pas de monde.
    fn poser_la_carte(&mut self, _vue: Option<Value>) {}

    /// La carte du combat à pied en cours, posée à chaque changement ; `None` : pas de combat sur une carte.
    fn poser_le_combat(&mut self, _vue: Option<Value>) {}

    /// Note au journal de l'appli (`genre`, `bilan`) ce que le joueur ne lit pas mais qui aide à comprendre une
    /// partie après coup ; sans journal, rien.
    fn noter(&mut self, _genre: &str, _bilan: &str) {}
}

/// Une console de test : des réponses écrites à l'avance, et tout ce qui a été dit.
#[derive(Debug, Default, Clone)]
pub struct ConsoleScriptee {
    pub reponses: std::collections::VecDeque<String>,
    pub dits: Vec<String>,
    pub choix: std::collections::VecDeque<usize>,
    pub carte: Option<Value>,
    pub combat: Option<Value>,
    /// Ce qui a été noté au journal : (genre, bilan).
    pub notes: Vec<(String, String)>,
}

impl ConsoleScriptee {
    pub fn new(reponses: &[&str]) -> Self {
        Self {
            reponses: reponses.iter().map(|r| r.to_string()).collect(),
            ..Self::default()
        }
    }

    /// Tout ce qui a été dit, en un seul texte.
    pub fn texte(&self) -> String {
        self.dits.join("\n")
    }
}

impl Console for ConsoleScriptee {
    fn entree(&mut self, invite: &str) -> Result<String, Interrompu> {
        self.dits.push(invite.to_string());
        // Plus de réponse écrite à l'avance : le joueur arrête.
        self.reponses.pop_front().ok_or(Interrompu)
    }

    fn sortie(&mut self, texte: &str) -> Result<(), Interrompu> {
        self.dits.push(texte.to_string());
        Ok(())
    }

    fn choisir(&mut self, titre: &str, options: &[OptionChoix]) -> Result<usize, Interrompu> {
        self.dits.push(titre.to_string());
        let indice = self.choix.pop_front().ok_or(Interrompu)?;
        match options.get(indice) {
            Some(o) if o.active() => Ok(indice),
            _ => Err(Interrompu),
        }
    }

    fn poser_la_carte(&mut self, vue: Option<Value>) {
        self.carte = vue;
    }

    fn poser_le_combat(&mut self, vue: Option<Value>) {
        self.combat = vue;
    }

    fn noter(&mut self, genre: &str, bilan: &str) {
        self.notes.push((genre.to_string(), bilan.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_console_scriptee_rejoue_ses_reponses_puis_s_interrompt() {
        let mut c = ConsoleScriptee::new(&["bonjour"]);
        assert_eq!(c.entree("> "), Ok("bonjour".to_string()));
        assert_eq!(c.entree("> "), Err(Interrompu));
        c.choix.push_back(1);
        let options = [OptionChoix::possible("A"), OptionChoix::grisee("B", "non")];
        assert_eq!(c.choisir("Quoi ?", &options), Err(Interrompu));
        c.sortie("fin").unwrap();
        assert!(c.texte().ends_with("fin"));
    }
}
